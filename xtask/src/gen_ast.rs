//! `gen-ast --pg 18` (milestone **M3**): pg-ast's node types, enums and
//! constants, from the vendored PostgreSQL headers.
//!
//! 1. Read nodes.h, primnodes.h, parsenodes.h, lockoptions.h and value.h
//!    with [`c_header`], in gen_node_support.pl's order, and check every
//!    input against `SHA256SUMS`.
//! 2. Keep the node types gram.y can construct ([`Model::load`]): every
//!    `makeNode(X)` in gram.y, every `makeNode(X)` in the constructors of
//!    makefuncs.c and value.c that gram.y calls (`makeFuncCall`,
//!    `makeString`, ...) or that those call, and then every node type that
//!    a kept type's fields point to, until nothing changes. The other node
//!    types of the five headers are the skipped list, which `run` prints.
//! 3. Map each field (`crates/pg-ast/src/lib.rs`, "Generated vs
//!    hand-written") and name everything as pg_query.rs does (same file,
//!    "Naming"; [`upper_camel`], [`field_name`], [`node_variant`]). Size
//!    each struct as rustc lays it out: one over 32 bytes, or with an
//!    8-byte field, is stored in a side vector, `BigNodes` (decision D19).
//! 4. Keep the enums those fields use or gram.y mentions, and the
//!    object-like `#define`s gram.y mentions (`FRAMEOPTION_*`, `CAS_*`,
//!    `FETCH_ALL`, the interval field numbers of datetime.h).
//! 5. Write [`OUTPUTS`]; `crates/pg-ast/generated/<pg>/README.md`
//!    describes each.
//!
//! [`Model`] is meant to be shared: gen-node-text and gen-actions need the
//! same node types with their C and Rust names, field kinds and outfuncs
//! macros, so they should call [`Model::load`] rather than read the headers
//! again.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::c_header::{self, Headers, NodeAttrs};
use crate::pin::Pin;

/// The files `gen-ast` writes. `README.md` beside them is hand-written.
pub const OUTPUTS: &[&str] = &[
    "nodes.rs",
    "enums.rs",
    "node_enum.rs",
    "children.rs",
    "equal.rs",
    "meta.rs",
    "view.rs",
];

/// The node headers, relative to `src/include`, in gen_node_support.pl's
/// order (`c_header::ALL_INPUT_FILES`).
const NODE_HEADERS: &[&str] = &[
    "nodes/nodes.h",
    "nodes/primnodes.h",
    "nodes/parsenodes.h",
    "nodes/lockoptions.h",
    "nodes/value.h",
];

/// The grammar, read for `makeNode(X)`, constructor calls, and the enums
/// and constants its actions use.
const GRAM_Y: &str = "src/backend/parser/gram.y";

/// Where the `make*` constructors gram.y calls are defined.
const CONSTRUCTOR_FILES: &[&str] = &["src/backend/nodes/makefuncs.c", "src/backend/nodes/value.c"];

/// Other headers whose object-like `#define`s gram.y uses: the interval
/// field numbers (`YEAR`, `MONTH`, ... in `INTERVAL_MASK(YEAR)`) and
/// `INTERVAL_FULL_RANGE`.
const DEFINE_FILES: &[&str] = &[
    "src/include/utils/datetime.h",
    "src/include/datatype/timestamp.h",
    "src/include/utils/timestamp.h",
];

/// Node types pg-ast writes by hand in `src/values.rs`: C name, Rust type,
/// `Node` variant. `List` is built into gen_node_support.pl rather than read
/// from pg_list.h (L159); `A_Const` holds a C union and has custom
/// copy, equal and out functions; the value nodes are tiny and special.
const HAND_WRITTEN: &[(&str, &str, &str)] = &[
    ("List", "List", "List"),
    ("A_Const", "AConst", "AConst"),
    ("Integer", "Integer", "Integer"),
    ("Float", "Float", "Float"),
    ("Boolean", "Boolean", "Boolean"),
    ("String", "PgString", "String"),
    ("BitString", "BitString", "BitString"),
];

/// A node type whose fields take more than this many bytes is stored in
/// `BigNodes` (decision D19), and so is one with an 8-byte field, which
/// would raise `Node`'s alignment and make every `Node` 40 bytes.
const INLINE_MAX: usize = 32;

/// `crates/pg-ast/generated/<feature>`.
pub fn output_dir(root: &Path, feature: &str) -> PathBuf {
    root.join("crates/pg-ast/generated").join(feature)
}

pub fn run(root: &Path, feature: &str) -> super::CmdResult {
    let pin = crate::pin::load(root, feature)?;
    let out = output_dir(root, feature);
    let model = generate(root, &pin, &out)?;
    let generated = model.nodes.iter().filter(|n| !n.hand_written).count();
    let big = model.nodes.iter().filter(|n| n.big).count();
    println!(
        "gen-ast: wrote {} for {} {}: {} node types ({generated} generated, {} hand-written; \
         {big} in BigNodes), {} enums, {} constants",
        out.strip_prefix(root).unwrap_or(&out).display(),
        pin.feature,
        pin.tag,
        model.nodes.len(),
        model.nodes.len() - generated,
        model.enums.len(),
        model.consts.len(),
    );
    let via: Vec<String> = model
        .nodes
        .iter()
        .filter(|n| n.reason != "gram.y" && n.reason != "hand-written" && !n.reason.ends_with("()"))
        .map(|n| format!("{} ({})", n.c_name, n.reason))
        .collect();
    println!(
        "gen-ast: {} of them only because a kept type's field points to them:",
        via.len()
    );
    for line in wrap(&via.join(", "), 76) {
        println!("  {line}");
    }
    println!(
        "gen-ast: skipped {} node types that gram.y never constructs:",
        model.skipped.len()
    );
    for line in wrap(&model.skipped.join(" "), 76) {
        println!("  {line}");
    }
    Ok(())
}

/// Build the model and write [`OUTPUTS`] into `out`.
pub fn generate(root: &Path, pin: &Pin, out: &Path) -> Result<Model, String> {
    let model = Model::load(root, &pin.feature)?;
    let header = header(pin);
    std::fs::create_dir_all(out).map_err(|e| format!("creating {}: {e}", out.display()))?;
    for (name, text) in [
        ("nodes.rs", render_nodes(&model)),
        ("enums.rs", render_enums(&model)),
        ("node_enum.rs", render_node_enum(&model)),
        ("children.rs", render_children(&model)),
        ("equal.rs", render_equal(&model)),
        ("meta.rs", render_meta(&model)),
        ("view.rs", render_view(&model)),
    ] {
        let path = out.join(name);
        std::fs::write(&path, format!("{header}{text}"))
            .map_err(|e| format!("writing {}: {e}", path.display()))?;
    }
    Ok(model)
}

/// The comment that starts every generated file.
fn header(pin: &Pin) -> String {
    format!(
        "// @generated by `cargo xtask gen-ast --pg {major}`. Do not edit.\n\
         //\n\
         // Source: PostgreSQL {tag} ({commit}),\n\
         // vendored in vendor/postgres/{f}: src/include/nodes/{{nodes,primnodes,\n\
         // parsenodes,lockoptions,value}}.h, read as gen_node_support.pl reads\n\
         // them; src/backend/parser/gram.y and src/backend/nodes/{{makefuncs,\n\
         // value}}.c for what gram.y constructs; the #defines of\n\
         // src/include/utils/{{datetime,timestamp}}.h and\n\
         // src/include/datatype/timestamp.h.\n\n",
        major = pin.feature.trim_start_matches("pg"),
        f = pin.feature,
        tag = pin.tag,
        commit = pin.commit,
    )
}

/// Everything the generated files say, built once from the vendored C.
pub struct Model {
    /// Node types in `NodeTag` order: gen_node_support.pl's `@node_types`
    /// order, restricted to the kept types.
    pub nodes: Vec<NodeModel>,
    pub enums: Vec<EnumModel>,
    pub consts: Vec<ConstModel>,
    /// Node types of the headers that gram.y cannot construct, in
    /// `@node_types` order (abstract types left out).
    pub skipped: Vec<String>,
}

/// One node type.
pub struct NodeModel {
    /// `SelectStmt`, `A_Expr`.
    pub c_name: String,
    /// The Rust type: `SelectStmt`, `AExpr`, `PgString`.
    pub rust_name: String,
    /// The `Node` and `NodeTag` variant, as pg_query.rs's `NodeEnum` names
    /// it ([`node_variant`]): `String` for `PgString`, and `SqlvalueFunction`
    /// for `SqlValueFunction`.
    pub variant: String,
    /// Defined in `crates/pg-ast/src/values.rs` ([`HAND_WRITTEN`]); its
    /// fields are not generated.
    pub hand_written: bool,
    pub file: String,
    pub line: usize,
    pub comment: Option<String>,
    pub attrs: NodeAttrs,
    /// What the struct declares, in order: the supertype member (`base`)
    /// if the supertype has fields, then the struct's own fields.
    pub members: Vec<Member>,
    /// Every field as gen_node_support.pl lists it (inherited ones first,
    /// as `base.relation`), which is the order outfuncs, copyfuncs and
    /// equalfuncs process them.
    pub fields: Vec<FieldModel>,
    /// `size_of` as rustc lays the struct out (fields sorted by alignment).
    pub size: usize,
    /// `align_of`: the widest member's.
    pub align: usize,
    /// Stored in `BigNodes`: `size > INLINE_MAX`, or an 8-byte field,
    /// which would make every `Node` 40 bytes instead of 36.
    pub big: bool,
    /// The why of keeping it: `gram.y`, a constructor such as
    /// `makeFuncCall()`, or `Type.field` for a type pulled in by a field.
    pub reason: String,
}

impl NodeModel {
    /// outfuncs' `WRITE_NODE_TYPE` label: `uc $n` (L938), so `A_Expr`
    /// prints as `A_EXPR` and `SelectStmt` as `SELECTSTMT`.
    pub fn label(&self) -> String {
        self.c_name.to_uppercase()
    }

    /// The `BigNodes` vector of a big type: `select_stmt`.
    pub fn big_vec(&self) -> String {
        snake(&self.rust_name)
    }

    /// How outfuncs writes this type.
    pub fn write_kind(&self) -> &'static str {
        let a = &self.attrs;
        if self.c_name == "List" || a.special_read_write {
            "Special"
        } else if a.nodetag_only {
            "None"
        } else if a.custom_read_write {
            "Custom"
        } else {
            "Generated"
        }
    }
}

/// A member of a generated struct.
pub struct Member {
    /// The Rust field name (`target_list`, `r#override`).
    pub rust_name: String,
    /// The C field name (`targetList`, `base`).
    pub c_name: String,
    /// The Rust type: `ListId`, `Option<Id<RangeVar>>`, `CreateStmt`.
    pub rust_type: String,
    /// Index into [`NodeModel::fields`], or `None` for the supertype member.
    pub field: Option<usize>,
    pub doc: String,
}

/// One field, in gen_node_support.pl's terms.
pub struct FieldModel {
    /// As outfuncs prints it after `:`: `targetList`, `base.relation`.
    pub c_name: String,
    /// The path from the struct in Rust: `target_list`, `base.relation`.
    pub rust_path: String,
    /// The script's normalized C type: `List*`, `char*`, `int16`.
    pub c_type: String,
    pub kind: FieldKind,
    pub attrs: Vec<String>,
    pub comment: Option<String>,
}

impl FieldModel {
    fn has_attr(&self, attr: &str) -> bool {
        self.attrs.iter().any(|a| a == attr)
    }

    /// The outfuncs.c macro gen_node_support.pl writes it with (L1000-L1176),
    /// or `None` for `read_write_ignore`.
    pub fn write_macro(&self) -> Option<&'static str> {
        if self.has_attr("read_write_ignore") {
            return None;
        }
        Some(match &self.kind {
            FieldKind::Bool => "WRITE_BOOL_FIELD",
            FieldKind::Loc => "WRITE_LOCATION_FIELD",
            FieldKind::Scalar(s) => s.write,
            FieldKind::Str => "WRITE_STRING_FIELD",
            FieldKind::Enum(_) => "WRITE_ENUM_FIELD",
            FieldKind::Node | FieldKind::NodeOf(_) | FieldKind::List => "WRITE_NODE_FIELD",
        })
    }

    /// How equalfuncs.c compares it (L767-L839): `COMPARE_LOCATION_FIELD`
    /// is a no-op, `CoercionForm` fields are never compared, and the
    /// `equal_ignore` attributes do what they say.
    pub fn equal_rule(&self) -> EqualRule {
        if self.has_attr("equal_ignore") {
            return EqualRule::Ignore;
        }
        match &self.kind {
            FieldKind::Loc => EqualRule::Ignore,
            FieldKind::Enum(e) if e == "CoercionForm" => EqualRule::Ignore,
            FieldKind::Scalar(_) | FieldKind::Enum(_) | FieldKind::Bool
                if self.has_attr("equal_ignore_if_zero") =>
            {
                EqualRule::IgnoreIfZero
            }
            _ => EqualRule::Compare,
        }
    }
}

/// How `equal()` treats a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EqualRule {
    Compare,
    Ignore,
    IgnoreIfZero,
}

/// The Rust shape of a field.
#[derive(Clone, PartialEq, Eq)]
pub enum FieldKind {
    /// `Node *`, or a pointer to an abstract type (`Expr *`):
    /// `Option<NodeId>`.
    Node,
    /// A pointer to a concrete node type (C name): `Option<Id<T>>`.
    NodeOf(String),
    /// `List *`: `ListId`.
    List,
    /// `char *`: `Option<StrId>`.
    Str,
    /// `ParseLoc`: `Loc`.
    Loc,
    Bool,
    Scalar(Scalar),
    /// A C enum (C name).
    Enum(String),
}

/// A C scalar type and how it maps.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Scalar {
    pub rust: &'static str,
    pub write: &'static str,
    /// The `pg_ast::FieldKind` variant `meta.rs` uses.
    pub meta: &'static str,
}

/// The scalar types gen_node_support.pl writes (L1013-L1076), as Rust
/// types of the same width (`long` is 64-bit: LP64).
fn scalar(c_type: &str) -> Option<Scalar> {
    let (rust, write, meta) = match c_type {
        "int" | "int32" => ("i32", "WRITE_INT_FIELD", "I32"),
        "int16" | "AttrNumber" => ("i16", "WRITE_INT_FIELD", "I16"),
        "StrategyNumber" => ("u16", "WRITE_INT_FIELD", "U16"),
        "uint32" | "bits32" | "BlockNumber" | "Index" | "SubTransactionId" => {
            ("u32", "WRITE_UINT_FIELD", "U32")
        }
        "Oid" | "RelFileNumber" => ("u32", "WRITE_OID_FIELD", "U32"),
        "int64" => ("i64", "WRITE_INT64_FIELD", "I64"),
        "long" => ("i64", "WRITE_LONG_FIELD", "I64"),
        "uint64" | "AclMode" => ("u64", "WRITE_UINT64_FIELD", "U64"),
        "char" => ("u8", "WRITE_CHAR_FIELD", "Char"),
        "double" | "Cardinality" | "Cost" | "Selectivity" => ("f64", "WRITE_FLOAT_FIELD", "F64"),
        _ => return None,
    };
    Some(Scalar { rust, write, meta })
}

impl FieldKind {
    /// `(size, align)` in bytes of the Rust type.
    fn layout(&self) -> (usize, usize) {
        match self {
            FieldKind::Bool => (1, 1),
            FieldKind::Scalar(s) => match s.rust {
                "u8" => (1, 1),
                "i16" | "u16" => (2, 2),
                "i64" | "u64" | "f64" => (8, 8),
                _ => (4, 4),
            },
            _ => (4, 4),
        }
    }
}

/// One enum.
pub struct EnumModel {
    pub c_name: String,
    pub rust_name: String,
    pub file: String,
    pub line: usize,
    pub comment: Option<String>,
    /// The C enumerators in order, after a synthetic `Undefined = 0` when C
    /// has no enumerator with value 0 ([`enum_model`]).
    pub variants: Vec<VariantModel>,
}

pub struct VariantModel {
    pub c_name: String,
    pub rust_name: String,
    pub value: i64,
    pub comment: Option<String>,
}

/// One constant from an object-like `#define`.
pub struct ConstModel {
    pub name: String,
    pub rust_type: &'static str,
    pub value: i64,
    /// The C replacement text, for the doc comment.
    pub c_text: String,
    pub file: String,
    pub line: usize,
}

/// Read a vendored file, checking it against `SHA256SUMS` first.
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

impl Model {
    /// Read the vendored C of `feature` and decide everything.
    pub fn load(root: &Path, feature: &str) -> Result<Model, String> {
        let mut texts = Vec::new();
        for h in NODE_HEADERS {
            texts.push((
                *h,
                read_vendored(root, feature, &format!("src/include/{h}"))?,
            ));
        }
        let refs: Vec<(&str, &str)> = texts.iter().map(|(f, t)| (*f, t.as_str())).collect();
        let headers = c_header::read(&refs)?;
        let gram = read_vendored(root, feature, GRAM_Y)?;
        let gram_code = c_header::without_comments(&gram);
        let mut functions = BTreeMap::new();
        for file in CONSTRUCTOR_FILES {
            let text = read_vendored(root, feature, file)?;
            functions.extend(c_functions(&c_header::without_comments(&text)));
        }
        let mut defines = headers.defines.clone();
        defines.extend(c_header::defines("gram.y", &gram));
        for file in DEFINE_FILES {
            let text = read_vendored(root, feature, file)?;
            let short = file.trim_start_matches("src/include/");
            defines.extend(c_header::defines(short, &text));
        }
        Model::build(&headers, &gram_code, &functions, &defines)
    }

    fn build(
        h: &Headers,
        gram: &str,
        functions: &BTreeMap<String, String>,
        defines: &[c_header::Define],
    ) -> Result<Model, String> {
        let kept = select(h, gram, functions)?;
        let gram_idents = identifiers(gram);

        // Enums: those the kept fields use, and those gram.y names (an
        // action can store an enumerator in an int, or test one).
        let mut enum_names: BTreeSet<String> = BTreeSet::new();
        for name in kept.keys() {
            if let Some(info) = h.nodes.get(name) {
                for f in &info.fields {
                    if h.enum_named(&f.c_type).is_some() {
                        enum_names.insert(f.c_type.clone());
                    }
                }
            }
        }
        for e in &h.enums {
            if gram_idents.contains(e.name.as_str())
                || e.variants
                    .iter()
                    .any(|v| gram_idents.contains(v.name.as_str()))
            {
                enum_names.insert(e.name.clone());
            }
        }
        // C's NodeTag numbers every node type, which pg-ast does itself.
        enum_names.remove("NodeTag");
        let enums: Vec<EnumModel> = h
            .enums
            .iter()
            .filter(|e| enum_names.contains(&e.name))
            .map(enum_model)
            .collect::<Result<_, _>>()?;
        let enum_set: HashSet<&str> = enums.iter().map(|e| e.c_name.as_str()).collect();

        // Node types, in @node_types order.
        let order: Vec<&String> = h
            .node_types
            .iter()
            .filter(|t| kept.contains_key(*t))
            .collect();
        let rust_names: HashMap<&str, String> = order
            .iter()
            .map(|t| {
                let rust = HAND_WRITTEN
                    .iter()
                    .find(|(c, _, _)| c == t)
                    .map_or_else(|| upper_camel(t), |(_, r, _)| (*r).to_owned());
                (t.as_str(), rust)
            })
            .collect();
        let mut nodes: Vec<NodeModel> = Vec::with_capacity(order.len());
        let mut sizes: HashMap<String, (usize, usize)> = HashMap::new();
        for t in order {
            let node = node_model(h, t, &kept[t], &rust_names, &enum_set, &sizes)?;
            sizes.insert(t.clone(), (node.size, node.align));
            nodes.push(node);
        }
        check_unique(
            nodes
                .iter()
                .map(|n| n.rust_name.as_str())
                .chain(enums.iter().map(|e| e.rust_name.as_str())),
            "Rust type name",
        )?;
        check_unique(nodes.iter().map(|n| n.variant.as_str()), "Node variant")?;

        let consts = const_models(h, defines, &gram_idents)?;
        let skipped = h
            .node_types
            .iter()
            .filter(|t| !kept.contains_key(*t))
            .filter(|t| h.nodes.get(*t).is_some_and(|n| !n.attrs.is_abstract))
            .cloned()
            .collect();
        Ok(Model {
            nodes,
            enums,
            consts,
            skipped,
        })
    }

    /// The node type with C name `c_name`.
    pub fn node(&self, c_name: &str) -> Option<&NodeModel> {
        self.nodes.iter().find(|n| n.c_name == c_name)
    }

    fn rust_name_of<'a>(&'a self, c_name: &'a str) -> &'a str {
        self.node(c_name)
            .map(|n| n.rust_name.as_str())
            .or_else(|| {
                self.enums
                    .iter()
                    .find(|e| e.c_name == c_name)
                    .map(|e| e.rust_name.as_str())
            })
            .unwrap_or(c_name)
    }
}

/// The node types to generate, each with why it is kept.
fn select(
    h: &Headers,
    gram: &str,
    functions: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    let mut kept: BTreeMap<String, String> = BTreeMap::new();
    for t in make_node_types(gram) {
        kept.entry(t).or_insert_with(|| "gram.y".into());
    }
    // The constructors gram.y calls, and the ones they call.
    let mut todo: Vec<String> = calls(gram)
        .into_iter()
        .filter(|f| functions.contains_key(f))
        .collect();
    let mut seen = HashSet::new();
    while let Some(f) = todo.pop() {
        if !seen.insert(f.clone()) {
            continue;
        }
        let body = &functions[&f];
        for t in make_node_types(body) {
            kept.entry(t).or_insert_with(|| format!("{f}()"));
        }
        todo.extend(
            calls(body)
                .into_iter()
                .filter(|g| functions.contains_key(g)),
        );
    }
    for (c, _, _) in HAND_WRITTEN {
        kept.entry((*c).to_owned())
            .or_insert_with(|| "hand-written".into());
    }
    // Close over the field types, and the supertypes whose fields are
    // inherited.
    let mut todo: Vec<String> = kept.keys().cloned().collect();
    while let Some(t) = todo.pop() {
        let Some(info) = h.nodes.get(&t) else {
            continue;
        };
        let mut wanted = Vec::new();
        if let Some((sup, _)) = &info.supertype {
            if h.nodes.get(sup).is_some_and(|s| !s.fields.is_empty()) {
                wanted.push((sup.clone(), format!("{t} (supertype)")));
            }
        }
        for f in &info.fields {
            if let Some(target) = pointee(&f.c_type) {
                let is_node = h.nodes.get(target).is_some_and(|n| !n.attrs.is_abstract);
                if is_node {
                    wanted.push((target.to_owned(), format!("{t}.{}", f.name)));
                }
            }
        }
        for (target, why) in wanted {
            if !kept.contains_key(&target) {
                kept.insert(target.clone(), why);
                todo.push(target);
            }
        }
    }
    for (t, why) in &kept {
        if HAND_WRITTEN.iter().any(|(c, _, _)| c == t) {
            continue;
        }
        match h.nodes.get(t) {
            None => {
                return Err(format!(
                    "{why} constructs {t}, which the headers do not define"
                ));
            }
            Some(n) if n.attrs.is_abstract || n.attrs.nodetag_only => {
                return Err(format!(
                    "{why} constructs {t}, which is abstract or nodetag_only"
                ));
            }
            Some(_) => {}
        }
    }
    Ok(kept)
}

/// The `X` of every `makeNode(X)` in `code`.
fn make_node_types(code: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (i, _) in code.match_indices("makeNode(") {
        if i > 0 && is_word_byte(code.as_bytes()[i - 1]) {
            continue;
        }
        let rest = &code[i + "makeNode(".len()..];
        let name: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if !name.is_empty() && rest[name.len()..].starts_with(')') {
            out.insert(name);
        }
    }
    out
}

/// Every identifier in `code` called as a function whose name starts with
/// `make` (`makeFuncCall(`, `makeString (`), `makeNode` aside.
fn calls(code: &str) -> BTreeSet<String> {
    let b = code.as_bytes();
    let mut out = BTreeSet::new();
    let mut i = 0;
    while i < b.len() {
        if is_word_byte(b[i]) && (i == 0 || !is_word_byte(b[i - 1])) {
            let len = b[i..].iter().take_while(|&&c| is_word_byte(c)).count();
            let word = &code[i..i + len];
            let after = code[i + len..].trim_start();
            if word.starts_with("make") && word != "makeNode" && after.starts_with('(') {
                out.insert(word.to_owned());
            }
            i += len;
        } else {
            i += 1;
        }
    }
    out
}

/// Every identifier in `code`.
fn identifiers(code: &str) -> HashSet<&str> {
    code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .collect()
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The functions of a comment-stripped C file in PostgreSQL's layout: the
/// name at the start of a line followed by `(`, the body from a line `{` to
/// a line `}`. Name to body.
fn c_functions(code: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut name: Option<String> = None;
    let mut body: Option<String> = None;
    for line in code.lines() {
        if let Some(b) = &mut body {
            if line == "}" {
                if let Some(n) = name.take() {
                    out.insert(n, std::mem::take(b));
                }
                body = None;
            } else {
                b.push_str(line);
                b.push('\n');
            }
        } else if line == "{" {
            if name.is_some() {
                body = Some(String::new());
            }
        } else {
            let len = line.bytes().take_while(|&c| is_word_byte(c)).count();
            if len > 0 && line[len..].starts_with('(') && !line.as_bytes()[0].is_ascii_digit() {
                name = Some(line[..len].to_owned());
            }
        }
    }
    out
}

/// `T` for a pointer type `T*` or `struct T*` (L813, L1166).
fn pointee(c_type: &str) -> Option<&str> {
    let base = c_type.strip_suffix('*')?;
    let base = base
        .strip_prefix("struct")
        .map_or(base, |b| b.trim_start_matches([' ', '\t']));
    (!base.is_empty() && base.bytes().all(is_word_byte)).then_some(base)
}

/// The Rust model of node type `t`.
fn node_model(
    h: &Headers,
    t: &str,
    reason: &str,
    rust_names: &HashMap<&str, String>,
    enums: &HashSet<&str>,
    sizes: &HashMap<String, (usize, usize)>,
) -> Result<NodeModel, String> {
    let rust_name = rust_names[t].clone();
    if let Some((_, rust, variant)) = HAND_WRITTEN.iter().find(|(c, _, _)| *c == t) {
        let info = h.nodes.get(t);
        return Ok(NodeModel {
            c_name: t.to_owned(),
            rust_name: (*rust).to_owned(),
            variant: (*variant).to_owned(),
            hand_written: true,
            file: info.map_or_else(|| "nodes/pg_list.h".into(), |i| i.file.clone()),
            line: info.map_or(0, |i| i.line),
            comment: None,
            attrs: info.map_or_else(
                || NodeAttrs {
                    special_read_write: true,
                    ..NodeAttrs::default()
                },
                |i| i.attrs.clone(),
            ),
            members: Vec::new(),
            fields: Vec::new(),
            // values.rs: an id or two, or an `Option<Value>` and a `Loc`.
            size: if *variant == "AConst" { 12 } else { 4 },
            align: 4,
            big: false,
            reason: reason.to_owned(),
        });
    }
    let info = &h.nodes[t];
    let mut fields = Vec::with_capacity(info.fields.len());
    for f in &info.fields {
        let kind = field_kind(&f.c_type, h, enums)
            .ok_or_else(|| format!("{t}.{}: no Rust mapping for C type {:?}", f.name, f.c_type))?;
        // `base.relation` is `base_stmt.relation`.
        let rust_path = f
            .name
            .split('.')
            .map(|part| field_name(t, part))
            .collect::<Vec<_>>()
            .join(".");
        fields.push(FieldModel {
            c_name: f.name.clone(),
            rust_path,
            c_type: f.c_type.clone(),
            kind,
            attrs: f.attrs.clone(),
            comment: f.comment.clone(),
        });
    }
    let mut members = Vec::new();
    let mut layout = Vec::new();
    if let Some((sup, member)) = &info.supertype {
        if let Some(&(size, align)) = sizes.get(sup) {
            members.push(Member {
                rust_name: field_name(t, member),
                c_name: member.clone(),
                rust_type: rust_names[sup.as_str()].clone(),
                field: None,
                doc: format!(
                    "`{sup} {member}`: the supertype's fields (`:{member}.*` in outfuncs)."
                ),
            });
            layout.push((size, align));
        }
    }
    for (i, f) in fields.iter().enumerate() {
        if f.c_name.contains('.') {
            continue;
        }
        let rust_type = rust_type(&f.kind, rust_names);
        members.push(Member {
            rust_name: f.rust_path.clone(),
            c_name: f.c_name.clone(),
            rust_type,
            field: Some(i),
            doc: field_doc(f),
        });
        layout.push(f.kind.layout());
    }
    check_unique(
        members.iter().map(|m| m.rust_name.as_str()),
        &format!("{t} field"),
    )?;
    let align = layout.iter().map(|l| l.1).max().unwrap_or(1);
    let size = layout.iter().map(|l| l.0).sum::<usize>().div_ceil(align) * align;
    Ok(NodeModel {
        c_name: t.to_owned(),
        variant: node_variant(t),
        rust_name,
        hand_written: false,
        file: info.file.clone(),
        line: info.line,
        comment: info.comment.clone(),
        attrs: info.attrs.clone(),
        members,
        fields,
        size,
        align,
        big: size > INLINE_MAX || align > 4,
        reason: reason.to_owned(),
    })
}

fn field_kind(c_type: &str, h: &Headers, enums: &HashSet<&str>) -> Option<FieldKind> {
    match c_type {
        "bool" => return Some(FieldKind::Bool),
        "ParseLoc" => return Some(FieldKind::Loc),
        "char*" => return Some(FieldKind::Str),
        "List*" => return Some(FieldKind::List),
        _ => {}
    }
    if let Some(s) = scalar(c_type) {
        return Some(FieldKind::Scalar(s));
    }
    if enums.contains(c_type) {
        return Some(FieldKind::Enum(c_type.to_owned()));
    }
    let target = pointee(c_type)?;
    if target == "Node" || h.nodes.get(target).is_some_and(|n| n.attrs.is_abstract) {
        return Some(FieldKind::Node);
    }
    if target == "List" {
        return Some(FieldKind::List);
    }
    h.nodes
        .contains_key(target)
        .then(|| FieldKind::NodeOf(target.to_owned()))
}

fn rust_type(kind: &FieldKind, rust_names: &HashMap<&str, String>) -> String {
    match kind {
        FieldKind::Node => "Option<NodeId>".into(),
        FieldKind::NodeOf(t) => format!("Option<Id<{}>>", rust_names[t.as_str()]),
        FieldKind::List => "ListId".into(),
        FieldKind::Str => "Option<StrId>".into(),
        FieldKind::Loc => "Loc".into(),
        FieldKind::Bool => "bool".into(),
        FieldKind::Scalar(s) => s.rust.into(),
        FieldKind::Enum(e) => upper_camel(e),
    }
}

/// `List *targetList`: the C declaration of a field.
fn c_decl(c_type: &str, name: &str) -> String {
    if let Some(base) = c_type.strip_suffix('*') {
        let stars = 1 + base.len() - base.trim_end_matches('*').len();
        let base = base.trim_end_matches('*');
        return format!("{base} {}{name}", "*".repeat(stars));
    }
    match c_type.find('[') {
        Some(i) => format!("{} {name}{}", &c_type[..i], &c_type[i..]),
        None => format!("{c_type} {name}"),
    }
}

fn field_doc(f: &FieldModel) -> String {
    let decl = c_decl(&f.c_type, &f.c_name);
    match &f.comment {
        Some(c) => format!("`{decl}`: {}", inline_doc(c)),
        None => format!("`{decl}`"),
    }
}

fn enum_model(e: &c_header::CEnum) -> Result<EnumModel, String> {
    let rust_name = upper_camel(&e.name);
    let mut variants = Vec::with_capacity(e.variants.len() + 1);
    // C has no enumerator with value 0, so `makeNode`'s zero fill needs
    // one: a synthetic `Undefined = 0`, as pg_query.rs names it.
    if !e.variants.iter().any(|v| v.value == 0) {
        variants.push(VariantModel {
            c_name: String::new(),
            rust_name: "Undefined".into(),
            value: 0,
            comment: None,
        });
    }
    for v in &e.variants {
        variants.push(VariantModel {
            c_name: v.name.clone(),
            rust_name: strip_enum_prefix(&rust_name, &upper_camel(&v.name)),
            value: v.value,
            comment: v.comment.clone(),
        });
    }
    check_unique(
        variants.iter().map(|v| v.rust_name.as_str()),
        &format!("{} variant", e.name),
    )?;
    let mut values = HashSet::new();
    for v in &variants {
        if !values.insert(v.value) {
            return Err(format!(
                "{}: two enumerators have the value {} ({}); Rust enums need distinct \
                 discriminants, so the generator has to learn aliases",
                e.name, v.value, v.c_name
            ));
        }
        if i32::try_from(v.value).is_err() {
            return Err(format!("{}: {} does not fit in an int", e.name, v.c_name));
        }
    }
    Ok(EnumModel {
        c_name: e.name.clone(),
        rust_name,
        file: e.file.clone(),
        line: e.line,
        comment: e.comment.clone(),
        variants,
    })
}

/// The object-like `#define`s gram.y mentions that are integer constants.
fn const_models(
    h: &Headers,
    defines: &[c_header::Define],
    gram_idents: &HashSet<&str>,
) -> Result<Vec<ConstModel>, String> {
    let mut out: Vec<ConstModel> = Vec::new();
    let mut seen = HashSet::new();
    let builtins = c_header::BUILTIN_CONSTS
        .iter()
        .map(|(n, v)| c_header::Define {
            name: (*n).to_owned(),
            value: v.to_string(),
            file: if n.starts_with("PG_") {
                "c.h"
            } else {
                "<limits.h>"
            }
            .into(),
            line: 0,
        });
    for d in defines.iter().cloned().chain(builtins) {
        if !gram_idents.contains(d.name.as_str()) || !seen.insert(d.name.clone()) {
            continue;
        }
        let Ok(value) = c_header::eval_define(&d.name, defines, &|id| h.enumerator(id)) else {
            continue;
        };
        let is_char = d.value.starts_with('\'');
        let rust_type = if is_char {
            "u8"
        } else if i32::try_from(value).is_ok() {
            "i32"
        } else {
            "i64"
        };
        out.push(ConstModel {
            name: d.name.clone(),
            rust_type,
            value,
            // Continuation lines joined, whitespace runs as one space.
            c_text: d.value.split_whitespace().collect::<Vec<_>>().join(" "),
            file: d.file.clone(),
            line: d.line,
        });
    }
    Ok(out)
}

fn check_unique<'a>(names: impl Iterator<Item = &'a str>, what: &str) -> Result<(), String> {
    let mut seen = HashSet::new();
    for n in names {
        if !seen.insert(n) {
            return Err(format!("two of {what} map to the Rust name {n}"));
        }
    }
    Ok(())
}

/// The words of an identifier as heck splits them, which prost-build (and
/// so pg_query.rs) uses: at non-alphanumerics, between a lowercase letter
/// (or a digit after one) and an uppercase letter, and before the last
/// capital of a run followed by a lowercase letter (`SQLValue` is `SQL`,
/// `Value`).
fn words(s: &str) -> Vec<&str> {
    #[derive(Clone, Copy, PartialEq)]
    enum Mode {
        Boundary,
        Lower,
        Upper,
    }
    let mut out = Vec::new();
    for word in s.split(|c: char| !c.is_alphanumeric()) {
        let chars: Vec<(usize, char)> = word.char_indices().collect();
        let mut init = 0;
        let mut mode = Mode::Boundary;
        for (k, &(i, c)) in chars.iter().enumerate() {
            let Some(&(next_i, next)) = chars.get(k + 1) else {
                out.push(&word[init..]);
                break;
            };
            let next_mode = if c.is_lowercase() {
                Mode::Lower
            } else if c.is_uppercase() {
                Mode::Upper
            } else {
                mode
            };
            if next_mode == Mode::Lower && next.is_uppercase() {
                out.push(&word[init..next_i]);
                init = next_i;
                mode = Mode::Boundary;
            } else if mode == Mode::Upper && c.is_uppercase() && next.is_lowercase() {
                out.push(&word[init..i]);
                init = i;
                mode = Mode::Boundary;
            } else {
                mode = next_mode;
            }
        }
    }
    out
}

/// prost-build's `to_upper_camel`: `A_Expr` is `AExpr`,
/// `SQLValueFunction` is `SqlValueFunction`, `LIMIT_OPTION_COUNT` is
/// `LimitOptionCount`.
pub fn upper_camel(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for w in words(s) {
        let mut chars = w.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(&chars.as_str().to_lowercase());
        }
    }
    if out == "Self" {
        out.push('_');
    }
    out
}

/// prost-build's `to_snake`: `targetList` is `target_list`; Rust keywords
/// become raw identifiers (`override` is `r#override`).
pub fn snake(s: &str) -> String {
    let ident = words(s)
        .iter()
        .map(|w| w.to_lowercase())
        .collect::<Vec<_>>()
        .join("_");
    const RAW: &[&str] = &[
        "as", "break", "const", "continue", "else", "enum", "false", "fn", "for", "if", "impl",
        "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "static",
        "struct", "trait", "true", "type", "unsafe", "use", "where", "while", "dyn", "abstract",
        "become", "box", "do", "final", "macro", "override", "priv", "typeof", "unsized",
        "virtual", "yield", "async", "await", "try", "gen",
    ];
    if RAW.contains(&ident.as_str()) {
        format!("r#{ident}")
    } else if ["self", "super", "extern", "crate"].contains(&ident.as_str()) {
        ident + "_"
    } else {
        ident
    }
}

/// libpg_query's protobuf name for a C identifier: an underscore between a
/// lowercase letter or digit and an uppercase letter, then lowercase, so
/// `targetList` is `target_list` and `hasTargetSRFs` is `has_target_srfs`.
/// It differs from heck's [`snake`] on runs of capitals, which heck splits
/// (`has_target_sr_fs`). Checked against every field of pg_query.rs 18.1's
/// `pg_query.proto`.
fn pg_query_underscore(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    let mut prev_lower = false;
    for c in s.chars() {
        if prev_lower && c.is_ascii_uppercase() {
            out.push('_');
        }
        prev_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// pg_query.rs's field name for field `c` of node type `t`: prost's
/// [`snake`] of libpg_query's protobuf name ([`pg_query_underscore`]),
/// except where pg_query.proto picks another name.
pub fn field_name(t: &str, c: &str) -> String {
    // pg_query.proto: `CreateStmt base_stmt = 1 [json_name="base"];`.
    const RENAMED: &[(&str, &str, &str)] = &[("CreateForeignTableStmt", "base", "base_stmt")];
    match RENAMED.iter().find(|(ty, f, _)| *ty == t && *f == c) {
        Some((_, _, name)) => (*name).to_owned(),
        None => snake(&pg_query_underscore(c)),
    }
}

/// pg_query.rs's `NodeEnum` variant for node type `t`: prost's
/// [`upper_camel`] of the `Node` oneof field, which is libpg_query's
/// protobuf name of the type. It is the type's own Rust name except on runs
/// of capitals: the type `SqlValueFunction` is the variant
/// `SqlvalueFunction`.
pub fn node_variant(t: &str) -> String {
    upper_camel(&pg_query_underscore(t))
}

/// prost-build's `strip_enum_prefix`: `LimitOptionCount` in `LimitOption`
/// is `Count`, but `JoinInner` in `JoinType` stays `JoinInner`.
fn strip_enum_prefix(prefix: &str, name: &str) -> String {
    match name.strip_prefix(prefix) {
        Some(rest) if rest.starts_with(|c: char| c.is_uppercase()) => rest.to_owned(),
        _ => name.to_owned(),
    }
}

/// A C comment as one Markdown paragraph whose characters are all literal.
fn inline_doc(comment: &str) -> String {
    let text = comment.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        if matches!(
            c,
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '&' | '#' | '|'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `///` lines for a doc comment: `first`, then the C comment as a text
/// block.
fn doc(out: &mut String, indent: &str, first: &str, comment: Option<&str>) {
    let _ = writeln!(out, "{indent}/// {first}");
    if let Some(c) = comment {
        let _ = writeln!(out, "{indent}///");
        let _ = writeln!(out, "{indent}/// ```text");
        for line in c.lines() {
            if line.is_empty() {
                let _ = writeln!(out, "{indent}///");
            } else {
                let _ = writeln!(out, "{indent}/// {line}");
            }
        }
        let _ = writeln!(out, "{indent}/// ```");
    }
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for w in text.split_whitespace() {
        if !line.is_empty() && line.len() + 1 + w.len() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(w);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// `nodes.rs`: the structs.
fn render_nodes(m: &Model) -> String {
    let mut out = String::new();
    out.push_str(
        "//! One struct per node type gram.y can construct, fields in C order and\n\
         //! mapped as `src/lib.rs` describes. `Default` is `makeNode`.\n\n",
    );
    let uses_values = m.nodes.iter().filter(|n| !n.hand_written).any(|n| {
        n.fields.iter().any(|f| {
            matches!(&f.kind, FieldKind::NodeOf(t) if m.node(t).is_some_and(|x| x.hand_written))
        })
    });
    out.push_str("#[allow(unused_imports)]\nuse super::enums::*;\n");
    out.push_str("use crate::ids::{Id, ListId, Loc, NodeId, StrId};\n");
    if uses_values {
        let names: BTreeSet<&str> = m
            .nodes
            .iter()
            .filter(|n| !n.hand_written)
            .flat_map(|n| &n.fields)
            .filter_map(|f| match &f.kind {
                FieldKind::NodeOf(t) => m.node(t).filter(|x| x.hand_written),
                _ => None,
            })
            .map(|n| n.rust_name.as_str())
            .collect();
        let names: Vec<&str> = names.into_iter().collect();
        if let [one] = names[..] {
            let _ = writeln!(out, "use crate::values::{one};");
        } else {
            let _ = writeln!(out, "use crate::values::{{{}}};", names.join(", "));
        }
    }
    for n in m.nodes.iter().filter(|n| !n.hand_written) {
        out.push('\n');
        let first = format!(
            "`{}` ({}, `{}` L{}).",
            n.c_name,
            if n.big {
                "in [`BigNodes`](crate::BigNodes)"
            } else {
                "inline"
            },
            n.file,
            n.line
        );
        doc(&mut out, "", &first, n.comment.as_deref());
        let eq = if n.fields.iter().any(|f| {
            f.kind.layout() == (8, 8) && matches!(&f.kind, FieldKind::Scalar(s) if s.rust == "f64")
        }) {
            ""
        } else {
            ", Eq"
        };
        let _ = writeln!(
            out,
            "#[derive(Clone, Copy, Debug, Default, PartialEq{eq})]\npub struct {} {{",
            n.rust_name
        );
        for mem in &n.members {
            let _ = writeln!(out, "    /// {}", mem.doc);
            let _ = writeln!(out, "    pub {}: {},", mem.rust_name, mem.rust_type);
        }
        out.push_str("}\n");
    }
    // Inline types must stay small (decision D19).
    out.push('\n');
    for n in m.nodes.iter().filter(|n| !n.hand_written && !n.big) {
        let _ = writeln!(
            out,
            "const _: () = assert!(std::mem::size_of::<{}>() <= {INLINE_MAX});",
            n.rust_name
        );
    }
    out
}

/// `enums.rs`: the enums and constants.
fn render_enums(m: &Model) -> String {
    let mut out = String::new();
    out.push_str(
        "//! The C enums the node types use or gram.y names, with C's\n\
         //! discriminants, and the integer `#define`s gram.y uses.\n",
    );
    for e in &m.enums {
        out.push('\n');
        let first = format!("`{}` (`{}` L{}).", e.c_name, e.file, e.line);
        doc(&mut out, "", &first, e.comment.as_deref());
        out.push_str(
            "#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]\n",
        );
        out.push_str("#[repr(i32)]\n");
        let _ = writeln!(out, "pub enum {} {{", e.rust_name);
        for v in &e.variants {
            if v.c_name.is_empty() {
                out.push_str(
                    "    /// Not a C enumerator: what `makeNode` leaves here before an\n\
                     \x20   /// action assigns one.\n",
                );
            } else {
                match &v.comment {
                    Some(c) => {
                        let _ = writeln!(out, "    /// `{}`: {}", v.c_name, inline_doc(c));
                    }
                    None => {
                        let _ = writeln!(out, "    /// `{}`", v.c_name);
                    }
                }
            }
            if v.value == 0 {
                out.push_str("    #[default]\n");
            }
            let _ = writeln!(
                out,
                "    {} = {},",
                v.rust_name,
                render_value(
                    v.value,
                    e.c_name == "PartitionStrategy" || e.c_name == "FunctionParameterMode"
                )
            );
        }
        out.push_str("}\n\n");
        let _ = writeln!(out, "impl {} {{", e.rust_name);
        out.push_str("    /// The enumerator whose C value is `v`.\n");
        out.push_str("    pub fn from_c(v: i32) -> Option<Self> {\n        Some(match v {\n");
        for v in &e.variants {
            let _ = writeln!(out, "            {} => Self::{},", v.value, v.rust_name);
        }
        out.push_str("            _ => return None,\n        })\n    }\n}\n");
    }
    out.push('\n');
    for c in &m.consts {
        if c.line == 0 {
            let _ = writeln!(
                out,
                "/// `{}`, from `{}`, which is not vendored (its LP64 value; `xtask/src/c_header.rs`).",
                c.name, c.file
            );
        } else {
            let _ = writeln!(
                out,
                "/// `#define {} {}` (`{}` L{}).",
                c.name, c.c_text, c.file, c.line
            );
        }
        let value = if c.rust_type == "u8" {
            match u8::try_from(c.value) {
                Ok(b) if b.is_ascii_graphic() && b != b'\'' && b != b'\\' => {
                    format!("b'{}'", b as char)
                }
                _ => c.value.to_string(),
            }
        } else if c.c_text.starts_with("0x") || c.c_text.starts_with("(0x") {
            format!("{:#x}", c.value)
        } else {
            c.value.to_string()
        };
        let _ = writeln!(out, "pub const {}: {} = {value};", c.name, c.rust_type);
    }
    out
}

/// A discriminant; character codes as `b'l' as i32` where C writes `'l'`.
fn render_value(v: i64, chars: bool) -> String {
    match u8::try_from(v) {
        Ok(b) if chars && b.is_ascii_alphabetic() => format!("b'{}' as i32", b as char),
        _ => v.to_string(),
    }
}

/// `node_enum.rs`: `Node`, `NodeTag`, `BigNodes` and the `NodeKind` impls.
fn render_node_enum(m: &Model) -> String {
    let mut out = String::new();
    out.push_str(
        "//! `Node`, `NodeTag` and `BigNodes`, and every node type's `NodeKind`\n\
         //! impl (through the macros of `src/pg18.rs`).\n\n",
    );
    out.push_str("use super::nodes::*;\nuse crate::values::*;\n\n");
    out.push_str(
        "/// Every node type of a raw parse tree, in gen_node_support.pl's order.\n\
         ///\n\
         /// A type over 32 bytes holds an index into [`BigNodes`] instead of its\n\
         /// fields (decision D19), so read fields with `Ast::get`, not by matching.\n",
    );
    out.push_str("#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub enum Node {\n");
    for n in &m.nodes {
        if n.big {
            let _ = writeln!(out, "    /// `{}`, in [`BigNodes`].", n.c_name);
            let _ = writeln!(out, "    {}(u32),", n.variant);
        } else {
            let _ = writeln!(out, "    /// `{}`.", n.c_name);
            let _ = writeln!(out, "    {}({}),", n.variant, n.rust_name);
        }
    }
    out.push_str("}\n\n");
    out.push_str(
        "/// `NodeTag` without payload, for `IsA` checks and dispatch. The numbering\n\
         /// is ours (dense, in [`Node`]'s order), not C's `nodetags.h`: nothing\n\
         /// observable depends on it.\n",
    );
    out.push_str("#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]\n#[repr(u16)]\npub enum NodeTag {\n");
    for (i, n) in m.nodes.iter().enumerate() {
        let _ = writeln!(out, "    {} = {i},", n.variant);
    }
    out.push_str("}\n\n");
    let _ = writeln!(
        out,
        "impl NodeTag {{\n    /// Every tag, in order: `ALL[t as usize] == t`.\n    pub const ALL: [NodeTag; {}] = [",
        m.nodes.len()
    );
    for n in &m.nodes {
        let _ = writeln!(out, "        NodeTag::{},", n.variant);
    }
    out.push_str("    ];\n}\n\n");
    out.push_str("impl Node {\n    /// `nodeTag(node)`.\n    pub fn tag(&self) -> NodeTag {\n        match self {\n");
    for n in &m.nodes {
        let _ = writeln!(
            out,
            "            Node::{v}(_) => NodeTag::{v},",
            v = n.variant
        );
    }
    out.push_str("        }\n    }\n}\n\n");
    out.push_str("inline_nodes! {\n");
    for n in m.nodes.iter().filter(|n| !n.big) {
        let _ = writeln!(out, "    {} => {},", n.rust_name, n.variant);
    }
    out.push_str("}\n\nbig_nodes! {\n");
    for n in m.nodes.iter().filter(|n| n.big) {
        let _ = writeln!(
            out,
            "    {} => {} in {},",
            n.rust_name,
            n.variant,
            n.big_vec()
        );
    }
    out.push_str("}\n");
    out
}

/// How a generated function reaches a node's fields: `n` is bound by the
/// match arm, or looked up in `BigNodes`.
fn bind(n: &NodeModel, big: &str, mutable: bool) -> (String, String) {
    if n.big {
        let pat = format!("Node::{}(i)", n.variant);
        // The arena made the index, so the `else` is never taken: a node
        // with a dangling index (none exists) would have no children and
        // copy as itself.
        let get = if mutable {
            format!(
                "let Some(mut n) = {big}.{}.get(i as usize).copied() else {{ return *node; }};",
                n.big_vec()
            )
        } else {
            format!(
                "let Some(n) = {big}.{}.get(*i as usize) else {{ return; }};",
                n.big_vec()
            )
        };
        (pat, get)
    } else if mutable {
        (format!("Node::{}(mut n)", n.variant), String::new())
    } else {
        (format!("Node::{}(n)", n.variant), String::new())
    }
}

/// The child fields of a node, in C order: node pointers and lists.
fn child_fields(n: &NodeModel) -> impl Iterator<Item = &FieldModel> {
    n.fields.iter().filter(|f| {
        matches!(
            f.kind,
            FieldKind::Node | FieldKind::NodeOf(_) | FieldKind::List
        )
    })
}

/// `children.rs`: child enumeration and the copy step of `copyObject`.
fn render_children(m: &Model) -> String {
    let mut out = String::new();
    out.push_str(
        "//! Child enumeration (`children_of`) and the per-node step of\n\
         //! `copyObject` (`copy_node`), both in C field order. Lists in `Node *`\n\
         //! fields are `List` nodes; value nodes and `A_Const` have no children.\n\n",
    );
    out.push_str("use super::node_enum::{BigNodes, Node};\nuse crate::walk::{Child, ChildMap};\n");
    out.push_str("#[allow(unused_imports)]\nuse crate::ids::Id;\n\n");
    out.push_str(
        "/// Call `f` with every child of `node`: a `Node *` or `T *` field that is\n\
         /// not NULL, or a `List *` field (NIL included), in C field order.\n",
    );
    out.push_str(
        "pub(crate) fn children_of(node: &Node, big: &BigNodes, f: &mut dyn FnMut(Child)) {\n",
    );
    out.push_str("    match node {\n");
    out.push_str("        Node::List(n) => f(Child::List(n.items)),\n");
    for n in m.nodes.iter().filter(|n| !n.hand_written) {
        if child_fields(n).next().is_none() {
            continue;
        }
        let (pat, get) = bind(n, "big", false);
        let _ = writeln!(out, "        {pat} => {{");
        if !get.is_empty() {
            let _ = writeln!(out, "            {get}");
        }
        for f in child_fields(n) {
            let p = &f.rust_path;
            match f.kind {
                FieldKind::Node => {
                    let _ = writeln!(
                        out,
                        "            if let Some(c) = n.{p} {{ f(Child::Node(c)); }}"
                    );
                }
                FieldKind::NodeOf(_) => {
                    let _ = writeln!(
                        out,
                        "            if let Some(c) = n.{p} {{ f(Child::Node(c.node())); }}"
                    );
                }
                _ => {
                    let _ = writeln!(out, "            f(Child::List(n.{p}));");
                }
            }
        }
        out.push_str("        }\n");
    }
    out.push_str("        _ => {}\n    }\n}\n\n");
    out.push_str(
        "/// A copy of `node` whose children are replaced through `map`, called in\n\
         /// the order of [`children_of`]. A big node gets a new slot in `big`.\n",
    );
    out.push_str("pub(crate) fn copy_node(node: &Node, big: &mut BigNodes, map: &mut dyn ChildMap) -> Node {\n");
    out.push_str("    match *node {\n");
    out.push_str("        Node::List(mut n) => {\n            n.items = map.list(n.items);\n            Node::List(n)\n        }\n");
    for n in m.nodes.iter().filter(|n| !n.hand_written) {
        if child_fields(n).next().is_none() {
            continue;
        }
        let (pat, get) = bind(n, "big", true);
        let _ = writeln!(out, "        {pat} => {{");
        if !get.is_empty() {
            let _ = writeln!(out, "            {get}");
        }
        for f in child_fields(n) {
            let p = &f.rust_path;
            match f.kind {
                FieldKind::Node => {
                    let _ = writeln!(out, "            n.{p} = n.{p}.map(|c| map.node(c));");
                }
                FieldKind::NodeOf(_) => {
                    let _ = writeln!(
                        out,
                        "            n.{p} = n.{p}.map(|c| Id::new_unchecked(map.node(c.node())));"
                    );
                }
                _ => {
                    let _ = writeln!(out, "            n.{p} = map.list(n.{p});");
                }
            }
        }
        if n.big {
            let _ = writeln!(
                out,
                "            Node::{}(push(&mut big.{}, n))",
                n.variant,
                n.big_vec()
            );
        } else {
            let _ = writeln!(out, "            Node::{}(n)", n.variant);
        }
        out.push_str("        }\n");
    }
    // A big node without children still needs a slot of its own.
    for n in m
        .nodes
        .iter()
        .filter(|n| n.big && child_fields(n).next().is_none())
    {
        let _ = writeln!(
            out,
            "        Node::{v}(i) => {{\n            let Some(n) = big.{b}.get(i as usize).copied() else {{ return *node; }};\n            Node::{v}(push(&mut big.{b}, n))\n        }}",
            v = n.variant,
            b = n.big_vec()
        );
    }
    out.push_str("        other => other,\n    }\n}\n\n");
    out.push_str(
        "/// Store `n` at the end of `v` and return its index. No type has more\n\
         /// nodes than the arena, which `NodeId::from_index` stops below 2^32 - 1,\n\
         /// so the index fits.\n\
         fn push<T>(v: &mut Vec<T>, n: T) -> u32 {\n\
         \x20   let index = u32::try_from(v.len()).unwrap_or(u32::MAX);\n\
         \x20   v.push(n);\n\
         \x20   index\n\
         }\n",
    );
    out
}

/// `equal.rs`: the per-node step of `equal()`.
fn render_equal(m: &Model) -> String {
    let mut out = String::new();
    out.push_str(
        "//! The per-node step of `equal()` (equalfuncs.c): `_equalX` for every\n\
         //! node type, with the children left to the iterative driver in\n\
         //! `crate::walk`.\n\n",
    );
    out.push_str("use super::node_enum::Node;\nuse crate::ast::Ast;\nuse crate::walk::{EqualMode, Pair, a_const_eq, str_eq};\n\n");
    out.push_str(
        "/// Compare two nodes' fields: scalars and strings here, children pushed\n\
         /// onto `pairs`. With `EqualMode::Equal` this is `equal()`: locations,\n\
         /// `CoercionForm` fields and `equal_ignore` fields are not compared, and\n\
         /// `equal_ignore_if_zero` fields only when both are non-zero.\n\
         /// `EqualMode::ExceptLocations` compares every field but locations, and\n\
         /// `EqualMode::Exact` every field.\n",
    );
    out.push_str("pub(crate) fn equal_node(a: &Ast, x: &Node, b: &Ast, y: &Node, mode: EqualMode, pairs: &mut Vec<Pair>) -> bool {\n");
    out.push_str("    match (x, y) {\n");
    out.push_str("        (Node::List(p), Node::List(q)) => {\n            pairs.push(Pair::Lists(p.items, q.items));\n            true\n        }\n");
    out.push_str("        (Node::AConst(p), Node::AConst(q)) => a_const_eq(a, p, b, q, mode),\n");
    out.push_str("        (Node::Integer(p), Node::Integer(q)) => p.ival == q.ival,\n");
    out.push_str(
        "        (Node::Float(p), Node::Float(q)) => str_eq(a, Some(p.fval), b, Some(q.fval)),\n",
    );
    out.push_str("        (Node::Boolean(p), Node::Boolean(q)) => p.boolval == q.boolval,\n");
    out.push_str(
        "        (Node::String(p), Node::String(q)) => str_eq(a, Some(p.sval), b, Some(q.sval)),\n",
    );
    out.push_str("        (Node::BitString(p), Node::BitString(q)) => str_eq(a, Some(p.bsval), b, Some(q.bsval)),\n");
    for n in m.nodes.iter().filter(|n| !n.hand_written) {
        let (px, gx, py, gy) = if n.big {
            (
                format!("Node::{}(i)", n.variant),
                format!(
                    "let Some(p) = a.big().{}.get(*i as usize) else {{ return false; }};",
                    n.big_vec()
                ),
                format!("Node::{}(j)", n.variant),
                format!(
                    "let Some(q) = b.big().{}.get(*j as usize) else {{ return false; }};",
                    n.big_vec()
                ),
            )
        } else {
            (
                format!("Node::{}(p)", n.variant),
                String::new(),
                format!("Node::{}(q)", n.variant),
                String::new(),
            )
        };
        let mut checks = Vec::new();
        let mut pushes = Vec::new();
        for f in &n.fields {
            let p = &f.rust_path;
            let rule = f.equal_rule();
            match f.kind {
                FieldKind::Node => pushes.push(format!("pairs.push(Pair::Nodes(p.{p}, q.{p}));")),
                FieldKind::NodeOf(_) => pushes.push(format!(
                    "pairs.push(Pair::Nodes(p.{p}.map(|c| c.node()), q.{p}.map(|c| c.node())));"
                )),
                FieldKind::List => pushes.push(format!("pairs.push(Pair::Lists(p.{p}, q.{p}));")),
                FieldKind::Str => checks.push(match rule {
                    EqualRule::Ignore => {
                        format!("(!mode.compares_ignored() || str_eq(a, p.{p}, b, q.{p}))")
                    }
                    _ => format!("str_eq(a, p.{p}, b, q.{p})"),
                }),
                // A location is compared only by `EqualMode::Exact`; the
                // other fields that `equal()` leaves out, by
                // `EqualMode::ExceptLocations` too.
                FieldKind::Loc if rule == EqualRule::Ignore => {
                    checks.push(format!("(!mode.compares_locations() || p.{p} == q.{p})"))
                }
                _ => checks.push(match rule {
                    EqualRule::Compare => format!("p.{p} == q.{p}"),
                    EqualRule::Ignore => format!("(!mode.compares_ignored() || p.{p} == q.{p})"),
                    EqualRule::IgnoreIfZero => format!(
                        "(p.{p} == q.{p} || (!mode.compares_ignored() && (p.{p} == Default::default() || q.{p} == Default::default())))"
                    ),
                }),
            }
        }
        let _ = writeln!(out, "        ({px}, {py}) => {{");
        if !gx.is_empty() {
            let _ = writeln!(out, "            {gx}\n            {gy}");
        }
        if pushes.is_empty() && checks.is_empty() {
            out.push_str("            let _ = (p, q, mode);\n            true\n");
        } else if pushes.is_empty() {
            let _ = writeln!(out, "            {}", checks.join("\n                && "));
        } else {
            if checks.is_empty() {
                out.push_str("            let _ = mode;\n");
            } else {
                // A lone check is already parenthesized when it has `||`.
                let cond = checks.join("\n                && ");
                let cond = if checks.len() == 1 && cond.starts_with('(') {
                    cond
                } else {
                    format!("({cond})")
                };
                let _ = writeln!(
                    out,
                    "            if !{cond} {{\n                return false;\n            }}"
                );
            }
            for push in &pushes {
                let _ = writeln!(out, "            {push}");
            }
            out.push_str("            true\n");
        }
        out.push_str("        }\n");
    }
    out.push_str("        _ => false,\n    }\n}\n");
    out
}

/// `meta.rs`: what the C says about each node type and field.
fn render_meta(m: &Model) -> String {
    let mut out = String::new();
    out.push_str(
        "//! What the headers say about every node type and field, for tools\n\
         //! that work from metadata (and for gen-node-text's checks).\n\n",
    );
    out.push_str("use super::enums as e;\nuse super::node_enum::NodeTag;\nuse crate::meta::{\n    EnumMeta, EnumeratorMeta, EqualRule, FieldKind, FieldMeta, NodeMeta, WriteKind,\n};\n\n");
    out.push_str("/// Every node type, indexed by `NodeTag as usize`.\n");
    let _ = writeln!(out, "pub static NODES: [NodeMeta; {}] = [", m.nodes.len());
    for n in &m.nodes {
        let _ = writeln!(out, "    NodeMeta {{");
        let _ = writeln!(out, "        tag: NodeTag::{},", n.variant);
        let _ = writeln!(out, "        c_name: {:?},", n.c_name);
        let _ = writeln!(out, "        rust_name: {:?},", n.rust_name);
        let _ = writeln!(out, "        label: {:?},", n.label());
        let _ = writeln!(out, "        write: WriteKind::{},", n.write_kind());
        let _ = writeln!(out, "        big: {},", n.big);
        let _ = writeln!(out, "        file: {:?},", n.file);
        let _ = writeln!(out, "        line: {},", n.line);
        if n.fields.is_empty() {
            out.push_str("        fields: &[],\n");
        } else {
            out.push_str("        fields: &[\n");
            for f in &n.fields {
                let kind = match &f.kind {
                    FieldKind::Node => "Node".to_owned(),
                    FieldKind::NodeOf(t) => format!(
                        "NodeOf(NodeTag::{})",
                        m.node(t).map_or(t.as_str(), |x| x.variant.as_str())
                    ),
                    FieldKind::List => "List".into(),
                    FieldKind::Str => "Str".into(),
                    FieldKind::Loc => "Loc".into(),
                    FieldKind::Bool => "Bool".into(),
                    FieldKind::Scalar(s) => s.meta.into(),
                    FieldKind::Enum(e) => format!("Enum({:?})", m.rust_name_of(e)),
                };
                let write = match f.write_macro() {
                    Some(w) => format!("Some({w:?})"),
                    None => "None".into(),
                };
                let rule = match f.equal_rule() {
                    EqualRule::Compare => "Compare",
                    EqualRule::Ignore => "Ignore",
                    EqualRule::IgnoreIfZero => "IgnoreIfZero",
                };
                let _ = writeln!(
                    out,
                    "            FieldMeta {{ c_name: {:?}, rust_name: {:?}, c_type: {:?}, kind: FieldKind::{kind}, write: {write}, equal: EqualRule::{rule} }},",
                    f.c_name,
                    f.rust_path.replace("r#", ""),
                    f.c_type
                );
            }
            out.push_str("        ],\n");
        }
        out.push_str("    },\n");
    }
    out.push_str("];\n");
    out.push_str(
        "\n/// Every enum, in `enums.rs`'s order. Each value is the Rust\n\
         /// discriminant (`Enum::Variant as i32`), so a test can compare what was\n\
         /// compiled with what a C compiler makes of the headers.\n",
    );
    let _ = writeln!(out, "pub static ENUMS: [EnumMeta; {}] = [", m.enums.len());
    for e in &m.enums {
        out.push_str("    EnumMeta {\n");
        let _ = writeln!(out, "        c_name: {:?},", e.c_name);
        let _ = writeln!(out, "        rust_name: {:?},", e.rust_name);
        let _ = writeln!(out, "        file: {:?},", e.file);
        let _ = writeln!(out, "        line: {},", e.line);
        out.push_str("        enumerators: &[\n");
        for v in &e.variants {
            let c_name = if v.c_name.is_empty() {
                "None".to_owned()
            } else {
                format!("Some({:?})", v.c_name)
            };
            let _ = writeln!(
                out,
                "            EnumeratorMeta {{ c_name: {c_name}, rust_name: {:?}, value: e::{}::{} as i32 }},",
                v.rust_name, e.rust_name, v.rust_name
            );
        }
        out.push_str("        ],\n    },\n");
    }
    out.push_str("];\n");
    out
}

/// `view.rs`: `NodeRef`, and an accessor per field on `View<'a, T>` for
/// every generated node type (the value nodes' are hand-written in
/// `src/view.rs`). The accessor of a field is named as pg_query.rs names
/// the field, and returns what `src/view.rs` lists for its kind.
fn render_view(m: &Model) -> String {
    let mut out = String::new();
    out.push_str(
        "//! `NodeRef`, with one variant per node type, and one accessor per field\n\
         //! on `View<'a, T>`, named as pg_query.rs names the field. `src/view.rs`\n\
         //! describes them; the value nodes' accessors are written there.\n\n",
    );
    out.push_str("#[allow(unused_imports)]\nuse super::enums::*;\n");
    out.push_str("use super::node_enum::{Node, NodeTag};\nuse super::nodes::*;\n");
    out.push_str("use crate::ast::Ast;\nuse crate::ids::NodeId;\nuse crate::values::*;\n");
    out.push_str(
        "use crate::view::{FieldsRead, ListRef, View, node_ref, node_view, read_hand_written, str_of};\n\n",
    );

    out.push_str(
        "/// A node of any type: one variant per node type, named as pg_query.rs's\n\
         /// `NodeEnum` names it (decision D11), each holding a [`View`] of the node.\n\
         /// [`NodeRef::new`] reads one from an [`Ast`]; a field's accessor returns\n\
         /// one for a `Node *` field.\n",
    );
    out.push_str("#[derive(Clone, Copy, Debug)]\n#[non_exhaustive]\npub enum NodeRef<'a> {\n");
    for n in &m.nodes {
        let _ = writeln!(out, "    /// `{}`.", n.c_name);
        let _ = writeln!(out, "    {}(View<'a, {}>),", n.variant, n.rust_name);
    }
    out.push_str("}\n\n");

    out.push_str("impl<'a> NodeRef<'a> {\n");
    out.push_str(
        "    /// The node `id` of `ast`; `None` if `ast` has no node `id` (an id\n\
         \x20   /// from another tree, or made up).\n",
    );
    out.push_str("    pub fn new(ast: &'a Ast, id: NodeId) -> Option<Self> {\n");
    out.push_str("        let big = ast.big();\n        Some(match ast.try_node(id)? {\n");
    for n in &m.nodes {
        if n.big {
            let _ = writeln!(
                out,
                "            Node::{v}(i) => NodeRef::{v}(View::from_parts(ast, id, big.{}.get(*i as usize)?)),",
                n.big_vec(),
                v = n.variant
            );
        } else {
            let _ = writeln!(
                out,
                "            Node::{v}(n) => NodeRef::{v}(View::from_parts(ast, id, n)),",
                v = n.variant
            );
        }
    }
    out.push_str("        })\n    }\n\n");
    for (name, ret, doc, body) in [
        ("id", "NodeId", "The node's id.", "v.id().node()"),
        ("ast", "&'a Ast", "The tree the node is in.", "v.ast()"),
    ] {
        let _ = writeln!(out, "    /// {doc}");
        let _ = writeln!(
            out,
            "    pub fn {name}(self) -> {ret} {{\n        match self {{"
        );
        for n in &m.nodes {
            let _ = writeln!(out, "            NodeRef::{}(v) => {body},", n.variant);
        }
        out.push_str("        }\n    }\n\n");
    }
    out.push_str(
        "    /// `nodeTag(node)`.\n    pub fn tag(self) -> NodeTag {\n        match self {\n",
    );
    for n in &m.nodes {
        let _ = writeln!(
            out,
            "            NodeRef::{v}(_) => NodeTag::{v},",
            v = n.variant
        );
    }
    out.push_str("        }\n    }\n\n");
    render_read_fields(m, &mut out);
    out.push_str("}\n");

    for n in &m.nodes {
        let _ = write!(
            out,
            "\nimpl<'a> From<View<'a, {t}>> for NodeRef<'a> {{\n    fn from(v: View<'a, {t}>) -> Self {{\n        NodeRef::{}(v)\n    }}\n}}\n",
            n.variant,
            t = n.rust_name
        );
    }

    for n in m
        .nodes
        .iter()
        .filter(|n| !n.hand_written && !n.members.is_empty())
    {
        let _ = write!(
            out,
            "\n/// `{}`'s fields.\nimpl<'a> View<'a, {}> {{\n",
            n.c_name, n.rust_name
        );
        for (k, mem) in n.members.iter().enumerate() {
            if k > 0 {
                out.push('\n');
            }
            let name = &mem.rust_name;
            let Some(i) = mem.field else {
                // The supertype's fields are stored in this node, so they
                // have no node id to make a `View` with.
                let _ = writeln!(out, "    /// {}", mem.doc);
                out.push_str(
                    "    ///\n    /// The stored struct: they are part of this node, not a node of\n\
                     \x20   /// their own.\n",
                );
                let _ = writeln!(
                    out,
                    "    pub fn {name}(self) -> &'a {} {{\n        &self.raw().{name}\n    }}",
                    mem.rust_type
                );
                continue;
            };
            let kind = &n.fields[i].kind;
            let ret = match kind {
                FieldKind::Node => "Option<NodeRef<'a>>".to_owned(),
                FieldKind::NodeOf(t) => format!("Option<View<'a, {}>>", m.rust_name_of(t)),
                FieldKind::List => "ListRef<'a>".to_owned(),
                FieldKind::Str => "Option<&'a str>".to_owned(),
                FieldKind::Loc => "i32".to_owned(),
                FieldKind::Bool | FieldKind::Scalar(_) | FieldKind::Enum(_) => {
                    mem.rust_type.clone()
                }
            };
            let body = accessor_body(kind, "self.ast()", &format!("self.raw().{name}"));
            let _ = writeln!(out, "    /// {}", mem.doc);
            let _ = writeln!(
                out,
                "    pub fn {name}(self) -> {ret} {{\n        {body}\n    }}"
            );
        }
        out.push_str("}\n");
    }
    out
}

/// What a field's accessor returns, given the tree (`ast`) and the stored
/// field (`place`).
fn accessor_body(kind: &FieldKind, ast: &str, place: &str) -> String {
    match kind {
        FieldKind::Node => format!("node_ref({ast}, {place})"),
        FieldKind::NodeOf(_) => format!("node_view({ast}, {place})"),
        FieldKind::List => format!("ListRef::new({ast}, {place})"),
        FieldKind::Str => format!("str_of({ast}, {place})"),
        FieldKind::Loc => format!("{place}.0"),
        FieldKind::Bool | FieldKind::Scalar(_) | FieldKind::Enum(_) => place.to_owned(),
    }
}

/// `NodeRef::read_fields`: every accessor of one node, in member order
/// (TODO.md item 8, decision D111). The supertype's accessor returns the
/// stored struct, whose fields are read as their own accessors would
/// return them. `src/view.rs`'s `read_hand_written` reads the accessors
/// written there.
fn render_read_fields(m: &Model, out: &mut String) {
    out.push_str(
        "    /// Call every accessor of the node, iterate every list that one\n\
         \x20   /// returns, and count what they return. It does not descend: the\n\
         \x20   /// nodes it counts are the ones [`NodeRef::descendants`] visits next.\n\
         \x20   /// The supertype's fields (`CreateForeignTableStmt.base`) are read\n\
         \x20   /// from the struct its accessor returns, and the accessors written\n\
         \x20   /// in `src/view.rs` are called too (module docs of [`crate::view`],\n\
         \x20   /// \"Reading every field\").\n",
    );
    out.push_str("    pub fn read_fields(self) -> FieldsRead {\n");
    out.push_str("        let mut r = FieldsRead::default();\n        match self {\n");
    for n in &m.nodes {
        if n.hand_written || n.members.is_empty() {
            let _ = writeln!(out, "            NodeRef::{}(_) => {{}}", n.variant);
            continue;
        }
        let _ = writeln!(out, "            NodeRef::{}(v) => {{", n.variant);
        for mem in &n.members {
            let name = &mem.rust_name;
            if let Some(i) = mem.field {
                let value = format!("v.{name}()");
                let _ = writeln!(
                    out,
                    "                {};",
                    read_call(&n.fields[i].kind, &value)
                );
                continue;
            }
            let _ = writeln!(
                out,
                "                let (ast, {name}) = (v.ast(), v.{name}());"
            );
            let prefix = format!("{name}.");
            for f in n.fields.iter().filter(|f| f.rust_path.starts_with(&prefix)) {
                let value = accessor_body(&f.kind, "ast", &f.rust_path);
                let _ = writeln!(out, "                {};", read_call(&f.kind, &value));
            }
        }
        out.push_str("            }\n");
    }
    out.push_str("        }\n        read_hand_written(self, &mut r);\n        r\n    }\n");
}

/// The call of `FieldsRead` that counts `value`, a field of kind `kind`.
fn read_call(kind: &FieldKind, value: &str) -> String {
    match kind {
        FieldKind::Node => format!("r.node({value})"),
        FieldKind::NodeOf(_) => format!("r.view({value})"),
        FieldKind::List => format!("r.list({value})"),
        FieldKind::Str => format!("r.str({value})"),
        FieldKind::Loc | FieldKind::Bool | FieldKind::Scalar(_) | FieldKind::Enum(_) => {
            format!("r.value({value})")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_prost() {
        assert_eq!(upper_camel("A_Expr"), "AExpr");
        assert_eq!(upper_camel("A_Expr_Kind"), "AExprKind");
        assert_eq!(upper_camel("SQLValueFunction"), "SqlValueFunction");
        assert_eq!(upper_camel("CTESearchClause"), "CteSearchClause");
        assert_eq!(upper_camel("PLAssignStmt"), "PlAssignStmt");
        assert_eq!(upper_camel("RangeTblRef"), "RangeTblRef");
        assert_eq!(upper_camel("JS_ENC_UTF8"), "JsEncUtf8");
        assert_eq!(field_name("SelectStmt", "targetList"), "target_list");
        assert_eq!(field_name("A_Expr", "rexpr_list_start"), "rexpr_list_start");
        assert_eq!(field_name("TypeName", "typeOid"), "type_oid");
        assert_eq!(field_name("Query", "hasTargetSRFs"), "has_target_srfs");
        assert_eq!(field_name("Query", "hasModifyingCTE"), "has_modifying_cte");
        assert_eq!(field_name("XmlExpr", "type"), "r#type");
        assert_eq!(field_name("CreateForeignTableStmt", "base"), "base_stmt");
        assert_eq!(snake("override"), "r#override");
        assert_eq!(node_variant("SelectStmt"), "SelectStmt");
        assert_eq!(node_variant("A_Const"), "AConst");
        assert_eq!(node_variant("SQLValueFunction"), "SqlvalueFunction");
        assert_eq!(node_variant("CTECycleClause"), "CtecycleClause");
        assert_eq!(node_variant("CreatePLangStmt"), "CreatePlangStmt");
        assert_eq!(
            strip_enum_prefix("LimitOption", &upper_camel("LIMIT_OPTION_COUNT")),
            "Count"
        );
        assert_eq!(
            strip_enum_prefix("JoinType", &upper_camel("JOIN_INNER")),
            "JoinInner"
        );
        assert_eq!(
            strip_enum_prefix("CteMaterialize", &upper_camel("CTEMaterializeDefault")),
            "Default"
        );
        assert_eq!(strip_enum_prefix("Foo", "Foobar"), "Foobar");
    }

    #[test]
    fn scanning_c() {
        let code = "x = makeNode(SelectStmt); y = makeFuncCall (a); remakeNode(Foo);\n";
        assert_eq!(
            make_node_types(code).into_iter().collect::<Vec<_>>(),
            ["SelectStmt"]
        );
        assert_eq!(
            calls(code).into_iter().collect::<Vec<_>>(),
            ["makeFuncCall"]
        );
        let f = c_functions(
            "A_Expr *\nmakeA_Expr(int kind,\n\t\tint x)\n{\n\treturn makeNode(A_Expr);\n}\n",
        );
        assert_eq!(f["makeA_Expr"], "\treturn makeNode(A_Expr);\n");
        assert_eq!(pointee("struct WindowDef*"), Some("WindowDef"));
        assert_eq!(pointee("List*"), Some("List"));
        assert_eq!(pointee("char"), None);
        assert_eq!(c_decl("List*", "targetList"), "List *targetList");
        assert_eq!(
            c_decl("struct SelectStmt*", "larg"),
            "struct SelectStmt *larg"
        );
        assert_eq!(c_decl("bool", "all"), "bool all");
    }

    #[test]
    fn inline_docs_are_literal() {
        assert_eq!(inline_doc("[NOT] IN\n   <list>"), "\\[NOT\\] IN \\<list\\>");
    }

    /// The bodies of the generated C functions named `{prefix}X`, by `X`.
    fn c_bodies<'a>(code: &'a str, prefix: &str) -> HashMap<&'a str, Vec<&'a str>> {
        let mut out = HashMap::new();
        let mut current: Option<(&str, Vec<&str>)> = None;
        for line in code.lines() {
            if let Some(rest) = line.strip_prefix(prefix) {
                let name = &rest[..rest.find('(').unwrap_or(rest.len())];
                current = Some((name, Vec::new()));
            } else if line == "}" {
                if let Some((name, body)) = current.take() {
                    out.insert(name, body);
                }
            } else if let Some((_, body)) = &mut current {
                if !matches!(line.trim(), "" | "{") {
                    body.push(line.trim());
                }
            }
        }
        out
    }

    /// `MACRO(arg, ...)` as `(MACRO, arg)`.
    fn macro_call(line: &str) -> Option<(&str, &str)> {
        let (name, args) = line.strip_suffix(");")?.split_once('(')?;
        Some((name, args.split(',').next()?.trim()))
    }

    /// The model against the C that gen_node_support.pl generated for the
    /// oracle's build (`crates/pg-oracle/scripts/build-pg.sh`): `NodeTag`
    /// order (nodetags.h), labels, fields and macros of every generated
    /// `_outX` (outfuncs.funcs.c), and the rule for every field of every
    /// generated `_equalX` (equalfuncs.funcs.c). Without that build it
    /// prints a note and passes.
    #[test]
    fn model_matches_the_oracles_generated_c() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let pin = crate::pin::load(root, "pg18").unwrap();
        let cache = std::env::var_os("TURSO_PG_PARSER_CACHE")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|h| Path::new(&h).join(".cache/turso-pg-parser"))
            });
        let Some(cache) = cache else {
            eprintln!("note: no HOME or TURSO_PG_PARSER_CACHE; skipped");
            return;
        };
        let nodes_dir = cache
            .join("postgres")
            .join(format!("{}-{}", pin.tag, pin.commit))
            .join("src/backend/nodes");
        let read = |f: &str| std::fs::read_to_string(nodes_dir.join(f));
        let (Ok(tags), Ok(outfuncs), Ok(equalfuncs)) = (
            read("nodetags.h"),
            read("outfuncs.funcs.c"),
            read("equalfuncs.funcs.c"),
        ) else {
            eprintln!("note: no oracle build in {}; skipped", nodes_dir.display());
            return;
        };
        let model = Model::load(root, "pg18").unwrap();

        // NodeTag: C's order, without the types left out.
        let c_tag: HashMap<&str, usize> = tags
            .lines()
            .filter_map(|l| l.trim().strip_prefix("T_")?.split_once(" = "))
            .filter_map(|(n, v)| Some((n, v.trim_end_matches(',').parse().ok()?)))
            .collect();
        let numbers: Vec<usize> = model
            .nodes
            .iter()
            .map(|n| c_tag[n.c_name.as_str()])
            .collect();
        assert!(numbers.windows(2).all(|w| w[0] < w[1]), "NodeTag order");

        let outs = c_bodies(&outfuncs, "_out");
        let equals = c_bodies(&equalfuncs, "_equal");
        let mut checked = 0;
        for n in model.nodes.iter().filter(|n| !n.hand_written) {
            let t = n.c_name.as_str();
            if n.write_kind() == "Generated" {
                let body = &outs[t];
                let label = format!("WRITE_NODE_TYPE(\"{}\");", n.label());
                assert_eq!(body.first().copied(), Some(label.as_str()), "{t}");
                let c: Vec<(&str, &str)> = body[1..].iter().filter_map(|l| macro_call(l)).collect();
                let ours: Vec<(&str, &str)> = n
                    .fields
                    .iter()
                    .filter_map(|f| Some((f.write_macro()?, f.c_name.as_str())))
                    .collect();
                assert_eq!(ours, c, "_out{t}");
            }
            if !n.attrs.custom_copy_equal && !n.attrs.no_equal {
                let body = &equals[t];
                let mut rules = HashMap::new();
                for (k, line) in body.iter().enumerate() {
                    if let Some((m, f)) = macro_call(line) {
                        let rule = match m {
                            "COMPARE_LOCATION_FIELD" | "COMPARE_COERCIONFORM_FIELD" => {
                                EqualRule::Ignore
                            }
                            _ => EqualRule::Compare,
                        };
                        rules.insert(f, rule);
                    } else if let Some(f) = line
                        .strip_prefix("if (a->")
                        .and_then(|r| r.split_once(" != b->"))
                        .map(|(f, _)| f)
                    {
                        // `equal_ignore_if_zero`, then `return false;`.
                        assert_eq!(body[k + 1], "return false;", "_equal{t}");
                        rules.insert(f, EqualRule::IgnoreIfZero);
                    }
                }
                for f in &n.fields {
                    let c = rules.remove(f.c_name.as_str()).unwrap_or(EqualRule::Ignore);
                    assert_eq!(f.equal_rule(), c, "_equal{t}: {}", f.c_name);
                }
                assert!(
                    rules.is_empty(),
                    "_equal{t} compares unknown fields {rules:?}"
                );
            }
            checked += 1;
        }
        assert_eq!(checked, 214);
    }
}
