//! A reader for PostgreSQL's node headers: the node structs, enums and
//! constants that `gen-ast` (and later `gen-node-text` and `gen-actions`)
//! generate code from (milestone **M3**).
//!
//! It is not a C parser. It follows the parsing rules of the vendored
//! `src/backend/nodes/gen_node_support.pl`, which generates PostgreSQL's own
//! `copyfuncs`, `equalfuncs`, `outfuncs` and `readfuncs` from the same
//! headers, line for line: the same comment stripping, the same per-line
//! patterns (hand-coded here, since xtask has no regex dependency), the
//! same handling of supertypes and `typedef` aliases, and the same errors.
//! A header the script reads is read the same way here, and one it rejects
//! is rejected here, with the script's message. The citations `L237` and
//! so on are lines of `gen_node_support.pl`.
//!
//! The script needs three things that it leaves to the C compiler, so this
//! reader adds them, in the same line-oriented style:
//!
//! * **enumerators and their values.** The script only collects enum names
//!   (L565-L569); outfuncs prints an enum field as its integer, so the
//!   generated Rust enums need the C discriminants. [`read`] evaluates them
//!   as C does: implicit values count up from the previous one, explicit
//!   ones are constant expressions (`1 << 3`, `'l'`, `AGGSPLITOP_COMBINE |
//!   AGGSPLITOP_SERIALIZE`, `PG_INT32_MAX`).
//! * **object-like `#define`s** (the script skips them, L244), which gram.y's
//!   actions use as flags and constants (`FRAMEOPTION_*`, `CURSOR_OPT_*`,
//!   `FETCH_ALL`). [`defines`] reads them from any C text, gram.y's prologue
//!   included.
//! * **comments.** The script drops them (L223-L234). This reader keeps the
//!   comment before each struct and enum and the comment of each field and
//!   enumerator, so the generated types carry PostgreSQL's documentation.

use std::collections::HashMap;

/// `@all_input_files` (L52-L76): every header the script reads, in its
/// order. The order matters: it is the order of `@node_types`, and so of
/// `NodeTag`. [`read`] takes any subsequence of it.
pub const ALL_INPUT_FILES: &[&str] = &[
    "nodes/nodes.h",
    "nodes/primnodes.h",
    "nodes/parsenodes.h",
    "nodes/pathnodes.h",
    "nodes/plannodes.h",
    "nodes/execnodes.h",
    "access/amapi.h",
    "access/cmptype.h",
    "access/sdir.h",
    "access/tableam.h",
    "access/tsmapi.h",
    "commands/event_trigger.h",
    "commands/trigger.h",
    "executor/tuptable.h",
    "foreign/fdwapi.h",
    "nodes/bitmapset.h",
    "nodes/extensible.h",
    "nodes/lockoptions.h",
    "nodes/miscnodes.h",
    "nodes/replnodes.h",
    "nodes/supportnodes.h",
    "nodes/value.h",
    "utils/rel.h",
];

/// `@nodetag_only_files` (L82-L96): node structs in these headers get only a
/// tag, no support functions.
pub const NODETAG_ONLY_FILES: &[&str] = &[
    "nodes/execnodes.h",
    "access/amapi.h",
    "access/sdir.h",
    "access/tableam.h",
    "access/tsmapi.h",
    "commands/event_trigger.h",
    "commands/trigger.h",
    "executor/tuptable.h",
    "foreign/fdwapi.h",
    "nodes/lockoptions.h",
    "nodes/miscnodes.h",
    "nodes/replnodes.h",
    "nodes/supportnodes.h",
];

/// The field attributes the script accepts (L466-L484); anything else is an
/// error, as there.
const FIELD_ATTRS: &[&str] = &[
    "copy_as_scalar",
    "custom_query_jumble",
    "equal_as_scalar",
    "equal_ignore",
    "equal_ignore_if_zero",
    "query_jumble_ignore",
    "query_jumble_location",
    "query_jumble_squash",
    "read_write_ignore",
    "write_only_relids",
    "write_only_nondefault_pathtarget",
    "write_only_req_outer",
];

/// Constants that the read headers use but take from headers outside
/// `ALL_INPUT_FILES`, with the values of a 64-bit Linux build (LP64), which
/// is what the oracle runs on.
///
/// * `PG_INT16_MIN` .. `PG_INT32_MAX` are `c.h`'s
///   (`#define PG_INT32_MAX (0x7FFFFFFF)` and so on).
/// * `INT_MAX` and `LONG_MAX` are `<limits.h>`'s. `FETCH_ALL` is `LONG_MAX`
///   (parsenodes.h), and the oracle prints `FETCH ALL c` as
///   `:howMany 9223372036854775807`. On LLP64 Windows it would be
///   2147483647.
pub const BUILTIN_CONSTS: &[(&str, i64)] = &[
    ("PG_INT16_MIN", -0x7FFF - 1),
    ("PG_INT16_MAX", 0x7FFF),
    ("PG_INT32_MIN", -0x7FFF_FFFF - 1),
    ("PG_INT32_MAX", 0x7FFF_FFFF),
    ("INT_MAX", 0x7FFF_FFFF),
    ("LONG_MAX", i64::MAX),
];

/// What [`read`] collected from a sequence of headers.
#[derive(Clone, Debug, Default)]
pub struct Headers {
    /// `@node_types`, in the script's order: `Node` and `List` (L120,
    /// L159), then every node struct and node `typedef` in file order.
    pub node_types: Vec<String>,
    /// `%node_type_info` and the per-type attribute lists, for every entry
    /// of `node_types` except `Node` and `List`.
    pub nodes: HashMap<String, NodeType>,
    /// Every `typedef enum`, in file order, with its enumerators.
    pub enums: Vec<CEnum>,
    /// The object-like `#define`s of the headers, in file order.
    pub defines: Vec<Define>,
}

/// One node type: a struct whose first member is `NodeTag type` or another
/// node type, or a `typedef` of a node type.
#[derive(Clone, Debug, Default)]
pub struct NodeType {
    /// The header, as in [`ALL_INPUT_FILES`].
    pub file: String,
    /// The line of `typedef struct Name`, or of the alias `typedef`.
    pub line: usize,
    /// The comment that ends on the line before `line`.
    pub comment: Option<String>,
    pub attrs: NodeAttrs,
    /// `typedef OpExpr DistinctExpr;` (L551-L564): the type this one copies
    /// its fields from. Node attributes are not copied, as in the script.
    /// No generator needs it; the tests check it.
    #[cfg_attr(not(test), allow(dead_code))]
    pub alias_of: Option<String>,
    /// `Expr xpr;` or `CreateStmt base;` as the first member (L297-L303):
    /// the supertype and the member's name.
    pub supertype: Option<(String, String)>,
    /// Fields in declaration order. A supertype's fields come first, named
    /// `base.relation` and so on (L382-L407); `Expr` has none.
    pub fields: Vec<Field>,
}

#[cfg(test)]
impl NodeType {
    /// The field named `name` (`base.relation` for an inherited one).
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == name)
    }
}

/// The node attributes of `pg_node_attr(...)` on a struct (L319-L371), and
/// the ones the script derives from the file or the supertype (L414-L429).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NodeAttrs {
    /// `abstract`: no tag, no support functions (`Node`, `Expr`, `Plan`, ...).
    pub is_abstract: bool,
    pub custom_copy_equal: bool,
    pub custom_read_write: bool,
    pub custom_query_jumble: bool,
    /// `no_copy`, or `no_copy_equal`, or inherited from the supertype.
    pub no_copy: bool,
    /// `no_equal`, or `no_copy_equal`, or inherited from the supertype.
    pub no_equal: bool,
    pub no_query_jumble: bool,
    pub no_read: bool,
    /// `nodetag_only`, or declared in one of [`NODETAG_ONLY_FILES`].
    pub nodetag_only: bool,
    pub special_read_write: bool,
    /// `nodetag_number(N)`.
    pub nodetag_number: Option<u32>,
}

/// One struct field, as the script records it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// The C name (`targetList`), or `supertype_field.name` for an
    /// inherited one (`base.relation`).
    pub name: String,
    /// The type as the script normalizes it (L451-L459): `const` and spaces
    /// before `*` removed (`List*`, `char*`, `struct WindowDef*`), an array
    /// size appended (`int[3]`), or `function pointer`.
    pub c_type: String,
    /// The field's `pg_node_attr(...)` attributes, e.g. `equal_ignore`,
    /// `array_size(nargs)`.
    pub attrs: Vec<String>,
    /// The (last physical) line of the declaration.
    pub line: usize,
    /// The comment on the declaration's last line, or else the comment that
    /// ends on the line before its first line.
    pub comment: Option<String>,
}

#[cfg(test)]
impl Field {
    /// Whether the field has attribute `attr`.
    pub fn has_attr(&self, attr: &str) -> bool {
        self.attrs.iter().any(|a| a == attr)
    }
}

/// A `typedef enum Name { ... } Name;`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CEnum {
    pub name: String,
    pub file: String,
    pub line: usize,
    /// The comment that ends on the line before `typedef enum`.
    pub comment: Option<String>,
    pub variants: Vec<Enumerator>,
}

/// One enumerator with its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Enumerator {
    pub name: String,
    pub value: i64,
    /// The comment on the enumerator's line, or else the one that ends on
    /// the line before.
    pub comment: Option<String>,
}

/// An object-like `#define NAME value` (continuation lines joined).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Define {
    pub name: String,
    /// The replacement text, trimmed; empty for `#define PARSENODES_H`.
    pub value: String,
    pub file: String,
    pub line: usize,
}

/// Read node headers, which must be given in [`ALL_INPUT_FILES`] order
/// (any subsequence of it): `(path relative to src/include, text)`.
pub fn read(files: &[(&str, &str)]) -> Result<Headers, String> {
    let mut h = Headers {
        node_types: vec!["Node".into(), "List".into()],
        ..Headers::default()
    };
    let mut next = 0;
    for &(file, text) in files {
        // L212-L215, loosened to a subsequence: we vendor only the headers
        // the raw parser's node types live in.
        match ALL_INPUT_FILES[next..].iter().position(|f| *f == file) {
            Some(i) => next += i + 1,
            None => {
                return Err(format!(
                    "{file}: not in gen_node_support.pl's input files, or out of order \
                     (expected a subsequence of {ALL_INPUT_FILES:?})"
                ));
            }
        }
        let stripped = strip_comments(text);
        h.defines.extend(defines_of_stripped(file, &stripped));
        read_file(&mut h, file, &stripped)?;
    }
    Ok(h)
}

/// The object-like `#define`s of any C text (for example gram.y, whose
/// prologue defines the `CAS_*` flags), in order. Function-like macros
/// (`#define IsA(nodeptr,_type_) ...`) are skipped.
pub fn defines(file: &str, text: &str) -> Vec<Define> {
    defines_of_stripped(file, &strip_comments(text))
}

/// `text` with every `/* comment */` replaced by the newlines it held, as
/// the script strips headers (L223-L234); for scanning gram.y and
/// makefuncs.c for calls.
pub fn without_comments(text: &str) -> String {
    strip_comments(text).content
}

/// The text with comments blanked out, and the comments.
struct Stripped {
    /// The file with every comment replaced by the newlines it contained
    /// (L223-L234), so line numbers stay right.
    content: String,
    comments: Vec<Comment>,
}

/// A `/* ... */` comment, with its first and last line (1-based).
struct Comment {
    first: usize,
    last: usize,
    text: String,
}

impl Stripped {
    /// The comment that starts on `line`.
    fn comment_on(&self, line: usize) -> Option<&str> {
        self.comments
            .iter()
            .find(|c| c.first == line)
            .map(|c| c.text.as_str())
    }

    /// The comment that ends on `line`.
    fn comment_ending_on(&self, line: usize) -> Option<&str> {
        self.comments
            .iter()
            .find(|c| c.last == line)
            .map(|c| c.text.as_str())
    }
}

/// L223-L234: `while ($raw =~ m{^(.*?)(/\*.*?\*/)(.*)$}s)`, which keeps only
/// the newlines of each comment. An unterminated `/*` stays, as there.
fn strip_comments(text: &str) -> Stripped {
    let mut content = String::with_capacity(text.len());
    let mut comments = Vec::new();
    let mut rest = text;
    let mut line = 1;
    while let Some(start) = rest.find("/*") {
        let Some(len) = rest[start + 2..].find("*/") else {
            break;
        };
        let end = start + 2 + len + 2;
        let before = &rest[..start];
        let comment = &rest[start..end];
        content.push_str(before);
        line += before.matches('\n').count();
        let newlines = comment.matches('\n').count();
        content.extend(std::iter::repeat_n('\n', newlines));
        comments.push(Comment {
            first: line,
            last: line + newlines,
            text: comment_text(comment),
        });
        line += newlines;
        rest = &rest[end..];
    }
    content.push_str(rest);
    Stripped { content, comments }
}

/// The words of a comment: `/*`, `*/`, the ` * ` margin and decoration
/// lines (`/* -----`) removed, the common indentation dropped.
fn comment_text(comment: &str) -> String {
    let inner = &comment[2..comment.len() - 2];
    let mut lines: Vec<&str> = inner
        .lines()
        .map(|l| {
            let t = l.trim_start();
            match t.strip_prefix('*') {
                Some(r) if !r.starts_with('/') => r,
                _ if l.trim().is_empty() => "",
                _ => l,
            }
        })
        .map(str::trim_end)
        .collect();
    // Decoration: lines of dashes or equals signs, as in
    // `/* ----------------\n *	Select Statement\n * ----------------\n */`.
    lines.retain(|l| {
        let t = l.trim();
        !(t.len() >= 3 && t.bytes().all(|b| b == b'-' || b == b'='))
    });
    while lines.first().is_some_and(|l| l.trim().is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    // Tabs to 4 columns, as PostgreSQL's pgindent assumes, then the common
    // indentation out.
    let lines: Vec<String> = lines.iter().map(|l| expand_tabs(l)).collect();
    let indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|l| l.get(indent..).unwrap_or("").trim_end())
        .collect::<Vec<_>>()
        .join("\n")
}

fn expand_tabs(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for c in line.chars() {
        if c == '\t' {
            let n = 4 - out.chars().count() % 4;
            out.extend(std::iter::repeat_n(' ', n));
        } else {
            out.push(c);
        }
    }
    out
}

/// `\s` in Perl.
fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

/// `\w` in Perl, for ASCII text.
fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The characters of `pg_node_attr(...)`'s argument: `[\w(), ]`.
fn is_attr_char(b: u8) -> bool {
    is_word(b) || matches!(b, b'(' | b')' | b',' | b' ')
}

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(is_word)
}

/// `s/\s*$//`.
fn trim_end_space(s: &str) -> &str {
    s.trim_end_matches(|c: char| c.is_ascii() && is_space(c as u8))
}

/// `^\s*pg_node_attr\(([\w(), ]*)\)$`: the attribute list.
fn match_attr_line(line: &str) -> Option<&str> {
    let t = line.trim_start_matches(|c: char| c.is_ascii() && is_space(c as u8));
    let inner = t.strip_prefix("pg_node_attr(")?.strip_suffix(')')?;
    inner.bytes().all(is_attr_char).then_some(inner)
}

/// `^\s*NodeTag\s+type;` (a prefix match).
fn is_node_tag_line(line: &str) -> bool {
    let b = line.as_bytes();
    let mut p = 0;
    while p < b.len() && is_space(b[p]) {
        p += 1;
    }
    let Some(rest) = line[p..].strip_prefix("NodeTag") else {
        return false;
    };
    let after = rest.trim_start_matches(|c: char| c.is_ascii() && is_space(c as u8));
    after.len() < rest.len() && after.starts_with("type;")
}

/// `\s*(\w+)\s+(\w+);`, unanchored: Perl takes the leftmost match, and the
/// script then checks only that one's `$1` against `@node_types`.
fn match_member(line: &str) -> Option<(&str, &str)> {
    let b = line.as_bytes();
    for start in 0..b.len() {
        let mut p = start;
        while p < b.len() && is_space(b[p]) {
            p += 1;
        }
        let w1 = p;
        while p < b.len() && is_word(b[p]) {
            p += 1;
        }
        if p == w1 {
            continue;
        }
        let w1_end = p;
        while p < b.len() && is_space(b[p]) {
            p += 1;
        }
        if p == w1_end {
            continue;
        }
        let w2 = p;
        while p < b.len() && is_word(b[p]) {
            p += 1;
        }
        if p > w2 && b.get(p) == Some(&b';') {
            return Some((&line[w1..w1_end], &line[w2..p]));
        }
    }
    None
}

/// `^\}\s*(?:\Q$name\E\s*)?;$`.
fn is_struct_end(line: &str, name: &str) -> bool {
    let Some(rest) = line.strip_prefix('}') else {
        return false;
    };
    let rest = rest.trim_start_matches(|c: char| c.is_ascii() && is_space(c as u8));
    if rest == ";" {
        return true;
    }
    rest.strip_prefix(name)
        .is_some_and(|r| r.trim_start_matches(|c: char| c.is_ascii() && is_space(c as u8)) == ";")
}

/// What the normal-field pattern (L440-L441) captured.
struct FieldMatch<'a> {
    c_type: &'a str,
    name: &'a str,
    array: Option<&'a str>,
    attrs: Option<&'a str>,
}

/// `^\s*(.+)\s*\b(\w+)(\[[\w\s+]+\])?\s*(?:pg_node_attr\(([\w(), ]*)\))?;`
/// with Perl's backtracking order: the leading `\s*` and `(.+)` as long as
/// possible, then the rest. Anything may follow the `;`.
fn match_field(line: &str) -> Option<FieldMatch<'_>> {
    let b = line.as_bytes();
    let lead_max = b.iter().take_while(|&&c| is_space(c)).count();
    for lead in (0..=lead_max).rev() {
        for j in (lead + 1..=b.len()).rev() {
            if let Some((name, array, attrs)) = match_field_tail(b, j) {
                return Some(FieldMatch {
                    c_type: &line[lead..j],
                    name: &line[name.0..name.1],
                    array: array.map(|(s, e)| &line[s..e]),
                    attrs: attrs.map(|(s, e)| &line[s..e]),
                });
            }
        }
    }
    None
}

type Span = (usize, usize);

/// The part of [`match_field`]'s pattern after `(.+)`, starting at `j`.
fn match_field_tail(b: &[u8], j: usize) -> Option<(Span, Option<Span>, Option<Span>)> {
    let mut p = j;
    while p < b.len() && is_space(b[p]) {
        p += 1;
    }
    // \b(\w+): a word that starts at p.
    if p >= b.len() || !is_word(b[p]) || (p > 0 && is_word(b[p - 1])) {
        return None;
    }
    let word_max = p + b[p..].iter().take_while(|&&c| is_word(c)).count();
    for word_end in (p + 1..=word_max).rev() {
        // (\[[\w\s+]+\])? tries the array size first.
        let mut arrays = Vec::with_capacity(2);
        if b.get(word_end) == Some(&b'[') {
            let run = b[word_end + 1..]
                .iter()
                .take_while(|&&c| is_word(c) || is_space(c) || c == b'+')
                .count();
            let close = word_end + 1 + run;
            if run > 0 && b.get(close) == Some(&b']') {
                arrays.push(Some((word_end, close + 1)));
            }
        }
        arrays.push(None);
        for array in arrays {
            let mut q = array.map_or(word_end, |(_, e)| e);
            while q < b.len() && is_space(b[q]) {
                q += 1;
            }
            if b[q..].starts_with(b"pg_node_attr(") {
                let s = q + "pg_node_attr(".len();
                let run = b[s..].iter().take_while(|&&c| is_attr_char(c)).count();
                // [\w(), ]* gives back characters until `\)` then `;` match.
                for e in (s..s + run).rev() {
                    if b[e] == b')' && b.get(e + 1) == Some(&b';') {
                        return Some(((p, word_end), array, Some((s, e))));
                    }
                }
            }
            if b.get(q) == Some(&b';') {
                return Some(((p, word_end), array, None));
            }
        }
    }
    None
}

/// The function-pointer pattern (L500-L501),
/// `^\s*([\w\s*]+)\s*\(\*(\w+)\)\s*\((.*)\)\s*(?:pg_node_attr\(([\w(), ]*)\))?;`:
/// the field name and attributes.
fn match_function_pointer(line: &str) -> Option<(&str, Option<&str>)> {
    let b = line.as_bytes();
    let open = line.find("(*")?;
    let ret = line[..open].trim();
    if ret.is_empty() || !ret.bytes().all(|c| is_word(c) || is_space(c) || c == b'*') {
        return None;
    }
    let name_start = open + 2;
    let name_len = b[name_start..].iter().take_while(|&&c| is_word(c)).count();
    if name_len == 0 || b.get(name_start + name_len) != Some(&b')') {
        return None;
    }
    let name = &line[name_start..name_start + name_len];
    let rest = line[name_start + name_len + 1..].trim_start();
    if !rest.starts_with('(') {
        return None;
    }
    // `\((.*)\)` is greedy: the arguments end at the last `)` after which
    // the rest of the pattern matches.
    let semi = rest.rfind(';')?;
    let before = trim_end_space(&rest[..semi]);
    if let Some(attr_start) = before.rfind("pg_node_attr(") {
        let attrs = before[attr_start + "pg_node_attr(".len()..].strip_suffix(')');
        let args = trim_end_space(&before[..attr_start]);
        if let Some(attrs) = attrs {
            if args.ends_with(')') && attrs.bytes().all(is_attr_char) {
                return Some((name, Some(attrs)));
            }
        }
    }
    before.ends_with(')').then_some((name, None))
}

/// The state of [`read_file`] between lines.
enum State {
    /// Outside any struct or enum.
    Outside,
    /// Inside `typedef struct Name` (L246-L538).
    Struct(StructState),
    /// Inside `typedef enum Name`, collecting enumerators.
    Enum(EnumState),
}

struct StructState {
    name: String,
    line: usize,
    /// `$subline`: logical lines seen since `typedef struct`.
    subline: usize,
    /// `$prevline`: the start of a declaration that continues.
    prevline: String,
    /// The physical line `prevline` started on.
    prevline_first: usize,
    is_node_struct: bool,
    supertype: Option<(String, String)>,
    node_attrs: String,
    node_attrs_line: usize,
    fields: Vec<Field>,
}

struct EnumState {
    name: String,
    line: usize,
    seen_brace: bool,
    variants: Vec<Enumerator>,
}

/// The per-line loop of L237-L571 for one file.
fn read_file(h: &mut Headers, file: &str, stripped: &Stripped) -> Result<(), String> {
    let mut state = State::Outside;
    for (index, raw) in stripped.content.split('\n').enumerate() {
        let lineno = index + 1;
        // L241-L244.
        let line = trim_end_space(raw);
        if line.is_empty() {
            continue;
        }
        if line.starts_with("#define") || line.starts_with("#ifdef") || line.starts_with("#endif") {
            continue;
        }
        match &mut state {
            State::Outside => {
                state = outside_line(h, file, stripped, line, lineno)?;
            }
            State::Enum(e) => {
                if enum_line(h, e, file, stripped, line, lineno)? {
                    let State::Enum(e) = std::mem::replace(&mut state, State::Outside) else {
                        unreachable!("matched above")
                    };
                    h.enums.push(CEnum {
                        comment: stripped.comment_ending_on(e.line - 1).map(str::to_owned),
                        name: e.name,
                        file: file.to_owned(),
                        line: e.line,
                        variants: e.variants,
                    });
                }
            }
            State::Struct(s) => {
                if struct_line(h, s, file, stripped, line, lineno)? {
                    let State::Struct(s) = std::mem::replace(&mut state, State::Outside) else {
                        unreachable!("matched above")
                    };
                    finish_struct(h, s, file, stripped)?;
                }
            }
        }
    }
    match state {
        State::Outside => Ok(()),
        // L573-L577.
        State::Struct(s) => Err(format!(
            "{file}:{}: could not find closing brace for struct \"{}\"",
            s.line, s.name
        )),
        State::Enum(e) => Err(format!(
            "{file}:{}: could not find closing brace for enum \"{}\"",
            e.line, e.name
        )),
    }
}

/// A line outside structs (L541-L570): a struct starts, a node type is
/// aliased, or an enum starts. Everything else is ignored.
fn outside_line(
    h: &mut Headers,
    file: &str,
    stripped: &Stripped,
    line: &str,
    lineno: usize,
) -> Result<State, String> {
    // ^(?:typedef )?struct (\w+)$
    let name = line
        .strip_prefix("typedef struct ")
        .or_else(|| line.strip_prefix("struct "));
    if let Some(name) = name {
        if is_ident(name) && name != "Node" {
            return Ok(State::Struct(StructState {
                name: name.to_owned(),
                line: lineno,
                subline: 0,
                prevline: String::new(),
                prevline_first: 0,
                is_node_struct: false,
                supertype: None,
                node_attrs: String::new(),
                node_attrs_line: 0,
                fields: Vec::new(),
            }));
        }
    }
    // ^typedef (\w+) (\w+);$ with $1 a node type.
    if let Some(rest) = line
        .strip_prefix("typedef ")
        .and_then(|r| r.strip_suffix(';'))
    {
        if let Some((of, name)) = rest.split_once(' ') {
            if is_ident(of) && is_ident(name) && h.node_types.iter().any(|t| t == of) {
                let fields = h
                    .nodes
                    .get(of)
                    .map(|n| n.fields.clone())
                    .unwrap_or_default();
                h.node_types.push(name.to_owned());
                h.nodes.insert(
                    name.to_owned(),
                    NodeType {
                        file: file.to_owned(),
                        line: lineno,
                        comment: stripped.comment_ending_on(lineno - 1).map(str::to_owned),
                        alias_of: Some(of.to_owned()),
                        fields,
                        ..NodeType::default()
                    },
                );
                return Ok(State::Outside);
            }
        }
    }
    // ^typedef enum (\w+)(\s*\/\*.*)?$
    if let Some(rest) = line.strip_prefix("typedef enum ") {
        let name_len = rest.bytes().take_while(|&c| is_word(c)).count();
        let after =
            rest[name_len..].trim_start_matches(|c: char| c.is_ascii() && is_space(c as u8));
        if name_len > 0 && (rest.len() == name_len || after.starts_with("/*")) {
            return Ok(State::Enum(EnumState {
                name: rest[..name_len].to_owned(),
                line: lineno,
                seen_brace: false,
                variants: Vec::new(),
            }));
        }
    }
    Ok(State::Outside)
}

/// A line inside a struct (L246-L538). Returns whether the struct ended.
fn struct_line(
    h: &mut Headers,
    s: &mut StructState,
    file: &str,
    stripped: &Stripped,
    line: &str,
    lineno: usize,
) -> Result<bool, String> {
    // L246-L267: wait for the whole logical line.
    let first_line;
    let joined;
    let line = if s.subline > 0 {
        if line.ends_with(';') {
            first_line = if s.prevline.is_empty() {
                lineno
            } else {
                s.prevline_first
            };
            joined = std::mem::take(&mut s.prevline) + line;
            joined.as_str()
        } else if s.prevline.is_empty() && match_attr_line(line).is_some() {
            first_line = lineno;
            line
        } else {
            if s.prevline.is_empty() {
                s.prevline_first = lineno;
            }
            s.prevline.push_str(line);
            s.prevline.push(' ');
            return Ok(false);
        }
    } else {
        first_line = lineno;
        line
    };

    s.subline += 1;
    if s.subline == 1 {
        // L274-L279.
        s.is_node_struct = false;
        s.supertype = None;
        if line == "{" {
            return Ok(false);
        }
        return Err(format!("{file}:{lineno}: expected opening brace"));
    }
    if s.subline == 2 {
        if let Some(attrs) = match_attr_line(line) {
            // L282-L289: node attributes; the line does not count.
            s.node_attrs = attrs.to_owned();
            s.node_attrs_line = lineno;
            s.subline -= 1;
            return Ok(false);
        }
        // L291-L305.
        if is_node_tag_line(line) {
            s.is_node_struct = true;
            return Ok(false);
        }
        if let Some((ty, field)) = match_member(line) {
            if h.node_types.iter().any(|t| t == ty) {
                s.is_node_struct = true;
                s.supertype = Some((ty.to_owned(), field.to_owned()));
                return Ok(false);
            }
        }
    }
    // L308.
    if is_struct_end(line, &s.name) {
        return Ok(true);
    }
    let comment = stripped
        .comment_on(lineno)
        .or_else(|| stripped.comment_ending_on(first_line - 1))
        .map(str::to_owned);
    if let Some(m) = match_field(line) {
        // L440-L496.
        if s.is_node_struct {
            let mut c_type = m.c_type.strip_prefix("const").map_or(m.c_type, |t| {
                t.trim_start_matches(|c: char| c.is_ascii() && is_space(c as u8))
            });
            c_type = trim_end_space(c_type);
            let mut c_type = c_type.to_owned();
            for stars in ["**", "*"] {
                if let Some(base) = c_type.strip_suffix(stars) {
                    let trimmed = trim_end_space(base);
                    if trimmed.len() < base.len() {
                        c_type = format!("{trimmed}{stars}");
                        break;
                    }
                }
            }
            if c_type.is_empty() {
                return Err(format!(
                    "{file}:{lineno}: cannot parse data type in \"{line}\""
                ));
            }
            let attrs = split_attrs(m.attrs);
            for a in &attrs {
                let ok = FIELD_ATTRS.contains(&a.as_str())
                    || ["array_size", "copy_as", "read_as"]
                        .iter()
                        .any(|f| call_arg(a, f).is_some_and(is_ident));
                if !ok {
                    return Err(format!("{file}:{lineno}: unrecognized attribute \"{a}\""));
                }
            }
            if let Some(array) = m.array {
                c_type.push_str(array);
            }
            s.fields.push(Field {
                name: m.name.to_owned(),
                c_type,
                attrs,
                line: lineno,
                comment,
            });
        }
        return Ok(false);
    }
    if let Some((name, attrs)) = match_function_pointer(line) {
        // L500-L531.
        if s.is_node_struct {
            let attrs = split_attrs(attrs);
            for a in &attrs {
                let ok = ["equal_ignore", "read_write_ignore"].contains(&a.as_str())
                    || ["copy_as", "read_as"]
                        .iter()
                        .any(|f| call_arg(a, f).is_some_and(is_ident));
                if !ok {
                    return Err(format!("{file}:{lineno}: unrecognized attribute \"{a}\""));
                }
            }
            s.fields.push(Field {
                name: name.to_owned(),
                c_type: "function pointer".into(),
                attrs,
                line: lineno,
                comment,
            });
        }
        return Ok(false);
    }
    // L534-L537.
    Err(format!("{file}:{lineno}: could not parse \"{line}\""))
}

/// `split /,\s*/, $attrs`.
fn split_attrs(attrs: Option<&str>) -> Vec<String> {
    match attrs {
        None | Some("") => Vec::new(),
        Some(a) => a.split(',').map(|s| s.trim_start().to_owned()).collect(),
    }
}

/// `^name\((...)\)$`: the argument of attribute `name(...)`.
pub fn call_arg<'a>(attr: &'a str, name: &str) -> Option<&'a str> {
    attr.strip_prefix(name)?
        .strip_prefix('(')?
        .strip_suffix(')')
}

/// L310-L436: the end of a struct. Node structs are recorded with their
/// attributes, supertype fields and derived attributes.
fn finish_struct(
    h: &mut Headers,
    s: StructState,
    file: &str,
    stripped: &Stripped,
) -> Result<(), String> {
    if !s.is_node_struct {
        return Ok(());
    }
    let mut attrs = NodeAttrs::default();
    if !s.node_attrs.is_empty() {
        for attr in s.node_attrs.split(',').map(str::trim_start) {
            match attr {
                "abstract" => attrs.is_abstract = true,
                "custom_copy_equal" => attrs.custom_copy_equal = true,
                "custom_read_write" => attrs.custom_read_write = true,
                "custom_query_jumble" => attrs.custom_query_jumble = true,
                "no_copy" => attrs.no_copy = true,
                "no_equal" => attrs.no_equal = true,
                "no_copy_equal" => {
                    attrs.no_copy = true;
                    attrs.no_equal = true;
                }
                "no_query_jumble" => attrs.no_query_jumble = true,
                "no_read" => attrs.no_read = true,
                "nodetag_only" => attrs.nodetag_only = true,
                "special_read_write" => attrs.special_read_write = true,
                _ => match call_arg(attr, "nodetag_number")
                    .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                    .and_then(|n| n.parse().ok())
                {
                    Some(n) => attrs.nodetag_number = Some(n),
                    None => {
                        return Err(format!(
                            "{file}:{}: unrecognized attribute \"{attr}\"",
                            s.node_attrs_line
                        ));
                    }
                },
            }
        }
    }

    // L382-L407: the supertype's fields first, renamed and with their
    // array_size references adjusted.
    let mut fields = Vec::new();
    if let Some((sup, member)) = &s.supertype {
        if let Some(info) = h.nodes.get(sup) {
            for f in &info.fields {
                let attrs = f
                    .attrs
                    .iter()
                    .map(|a| match call_arg(a, "array_size") {
                        Some(n) if is_ident(n) => format!("array_size({member}.{n})"),
                        _ => a.clone(),
                    })
                    .collect();
                fields.push(Field {
                    name: format!("{member}.{}", f.name),
                    attrs,
                    ..f.clone()
                });
            }
        }
    }
    fields.extend(s.fields);

    // L414-L429.
    if NODETAG_ONLY_FILES.contains(&file) {
        attrs.nodetag_only = true;
    }
    if let Some((sup, _)) = &s.supertype {
        if let Some(info) = h.nodes.get(sup) {
            let a = &info.attrs;
            attrs.no_copy |= a.no_copy;
            attrs.no_equal |= a.no_equal;
            attrs.no_read |= a.no_read;
            attrs.no_query_jumble |= a.no_query_jumble;
        }
    }

    h.node_types.push(s.name.clone());
    h.nodes.insert(
        s.name,
        NodeType {
            comment: stripped.comment_ending_on(s.line - 1).map(str::to_owned),
            file: file.to_owned(),
            line: s.line,
            attrs,
            alias_of: None,
            supertype: s.supertype,
            fields,
        },
    );
    Ok(())
}

/// A line inside `typedef enum Name`: `{`, enumerators, preprocessor lines
/// (the `NodeTag` enum `#include`s its body), and `} Name;`. Returns
/// whether the enum ended.
fn enum_line(
    h: &Headers,
    e: &mut EnumState,
    file: &str,
    stripped: &Stripped,
    line: &str,
    lineno: usize,
) -> Result<bool, String> {
    let t = line.trim();
    if !e.seen_brace {
        if t == "{" {
            e.seen_brace = true;
            return Ok(false);
        }
        return Err(format!(
            "{file}:{lineno}: expected opening brace of enum \"{}\"",
            e.name
        ));
    }
    if t.starts_with('#') {
        return Ok(false);
    }
    if let Some(rest) = t.strip_prefix('}') {
        let rest = rest.trim_start();
        let name = rest.strip_suffix(';').map(str::trim_end);
        if name.is_some_and(|n| n.is_empty() || n == e.name) {
            return Ok(true);
        }
        return Err(format!(
            "{file}:{lineno}: could not parse end of enum \"{line}\""
        ));
    }
    let comment = stripped
        .comment_on(lineno)
        .or_else(|| stripped.comment_ending_on(lineno - 1))
        .map(str::to_owned);
    for item in t.split(',') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let (name, value) = match item.split_once('=') {
            Some((n, v)) => (n.trim(), Some(v.trim())),
            None => (item, None),
        };
        if !is_ident(name) {
            return Err(format!(
                "{file}:{lineno}: could not parse enumerator \"{item}\""
            ));
        }
        let value = match value {
            Some(expr) => eval(expr, |id| {
                e.variants
                    .iter()
                    .find(|v| v.name == id)
                    .map(|v| v.value)
                    .or_else(|| h.enumerator(id))
                    .or_else(|| h.define_value(id))
            })
            .map_err(|err| format!("{file}:{lineno}: enumerator {name}: {err}"))?,
            None => match e.variants.last() {
                None => 0,
                Some(prev) => prev
                    .value
                    .checked_add(1)
                    .ok_or_else(|| format!("{file}:{lineno}: enumerator {name} overflows"))?,
            },
        };
        e.variants.push(Enumerator {
            name: name.to_owned(),
            value,
            comment: comment.clone(),
        });
    }
    Ok(false)
}

/// The object-like `#define`s of comment-stripped text, with continuation
/// lines joined.
fn defines_of_stripped(file: &str, stripped: &Stripped) -> Vec<Define> {
    let mut out = Vec::new();
    let mut lines = stripped.content.split('\n').enumerate();
    while let Some((index, line)) = lines.next() {
        let t = line.trim_start();
        let Some(rest) = t.strip_prefix('#') else {
            continue;
        };
        let Some(rest) = rest.trim_start().strip_prefix("define") else {
            continue;
        };
        if !rest.starts_with([' ', '\t']) {
            continue;
        }
        let mut text = rest.trim_end().to_owned();
        while let Some(body) = text.strip_suffix('\\') {
            text = body.to_owned();
            match lines.next() {
                Some((_, more)) => {
                    text.push(' ');
                    text.push_str(more.trim_end());
                }
                None => break,
            }
        }
        let text = text.trim_start();
        let name_len = text.bytes().take_while(|&c| is_word(c)).count();
        if name_len == 0 || text[name_len..].starts_with('(') {
            continue;
        }
        out.push(Define {
            name: text[..name_len].to_owned(),
            value: text[name_len..].trim().to_owned(),
            file: file.to_owned(),
            line: index + 1,
        });
    }
    out
}

impl Headers {
    /// The value of an enumerator of any enum read so far.
    pub fn enumerator(&self, name: &str) -> Option<i64> {
        self.enums
            .iter()
            .flat_map(|e| &e.variants)
            .find(|v| v.name == name)
            .map(|v| v.value)
    }

    /// The enum named `name`.
    pub fn enum_named(&self, name: &str) -> Option<&CEnum> {
        self.enums.iter().find(|e| e.name == name)
    }

    /// The value of the object-like macro `name`, if it is a constant
    /// integer expression: one of [`Headers::defines`], or a
    /// [`BUILTIN_CONSTS`] entry.
    pub fn define_value(&self, name: &str) -> Option<i64> {
        eval_define(name, &self.defines, &|id| self.enumerator(id)).ok()
    }
}

/// The value of macro `name` among `defines` (or [`BUILTIN_CONSTS`]), with
/// other macros it mentions expanded textually as the C preprocessor does,
/// and remaining identifiers looked up with `lookup` (enumerators).
pub fn eval_define(
    name: &str,
    defines: &[Define],
    lookup: &dyn Fn(&str) -> Option<i64>,
) -> Result<i64, String> {
    let mut tokens = vec![Token::Ident(name.to_owned())];
    // Expand until no macro is left. A macro is not expanded inside its
    // own expansion in C; a bound on the rounds catches such cycles.
    for _ in 0..64 {
        let mut changed = false;
        let mut out = Vec::with_capacity(tokens.len());
        for t in tokens {
            match &t {
                Token::Ident(id) => match defines.iter().find(|d| d.name == *id) {
                    Some(d) => {
                        out.extend(tokenize(&d.value)?);
                        changed = true;
                    }
                    None => out.push(t),
                },
                _ => out.push(t),
            }
        }
        tokens = out;
        if !changed {
            return eval_tokens(&tokens, &|id| {
                BUILTIN_CONSTS
                    .iter()
                    .find(|(n, _)| *n == id)
                    .map(|(_, v)| *v)
                    .or_else(|| lookup(id))
            });
        }
    }
    Err(format!("macro {name} expands too deeply"))
}

/// Evaluate a C integer constant expression, looking identifiers up with
/// `lookup` (then [`BUILTIN_CONSTS`]).
pub fn eval(expr: &str, lookup: impl Fn(&str) -> Option<i64>) -> Result<i64, String> {
    eval_tokens(&tokenize(expr)?, &|id| {
        lookup(id).or_else(|| {
            BUILTIN_CONSTS
                .iter()
                .find(|(n, _)| *n == id)
                .map(|(_, v)| *v)
        })
    })
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Num(i64),
    Ident(String),
    Op(&'static str),
}

/// The operators the headers' constant expressions use, longest first.
const OPS: &[&str] = &[
    "<<", ">>", "(", ")", "|", "&", "^", "+", "-", "*", "/", "%", "~", "!",
];

fn tokenize(text: &str) -> Result<Vec<Token>, String> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut p = 0;
    while p < b.len() {
        let c = b[p];
        if is_space(c) {
            p += 1;
        } else if c.is_ascii_digit() {
            let len = b[p..].iter().take_while(|&&c| is_word(c)).count();
            let lit = &text[p..p + len];
            let digits = lit.trim_end_matches(['u', 'U', 'l', 'L']);
            let value = if let Some(hex) = digits
                .strip_prefix("0x")
                .or_else(|| digits.strip_prefix("0X"))
            {
                i64::from_str_radix(hex, 16)
            } else if digits.len() > 1 && digits.starts_with('0') {
                i64::from_str_radix(&digits[1..], 8)
            } else {
                digits.parse()
            };
            out.push(Token::Num(
                value.map_err(|_| format!("bad integer literal {lit:?}"))?,
            ));
            p += len;
        } else if is_word(c) {
            let len = b[p..].iter().take_while(|&&c| is_word(c)).count();
            out.push(Token::Ident(text[p..p + len].to_owned()));
            p += len;
        } else if c == b'\'' {
            // A character constant: 'l', '\0', '\''.
            let (value, len) = match (b.get(p + 1), b.get(p + 2), b.get(p + 3)) {
                (Some(b'\\'), Some(&e), Some(b'\'')) => {
                    let v = match e {
                        b'0' => 0,
                        b'n' => b'\n',
                        b't' => b'\t',
                        b'\\' | b'\'' | b'"' => e,
                        _ => return Err(format!("unknown escape in {text:?}")),
                    };
                    (v, 4)
                }
                (Some(&ch), Some(b'\''), _) if ch != b'\\' && ch.is_ascii() => (ch, 3),
                _ => return Err(format!("bad character constant in {text:?}")),
            };
            out.push(Token::Num(i64::from(value)));
            p += len;
        } else {
            match OPS.iter().find(|op| text[p..].starts_with(**op)) {
                Some(op) => {
                    out.push(Token::Op(op));
                    p += op.len();
                }
                None => return Err(format!("cannot evaluate {text:?}")),
            }
        }
    }
    Ok(out)
}

/// Binary operators by C precedence (higher binds tighter).
fn binary_precedence(op: &str) -> Option<u8> {
    Some(match op {
        "*" | "/" | "%" => 10,
        "+" | "-" => 9,
        "<<" | ">>" => 8,
        "&" => 5,
        "^" => 4,
        "|" => 3,
        _ => return None,
    })
}

/// Operator-precedence evaluation with explicit stacks (no recursion).
fn eval_tokens(tokens: &[Token], lookup: &dyn Fn(&str) -> Option<i64>) -> Result<i64, String> {
    #[derive(Clone, Copy, PartialEq)]
    enum Pending {
        Open,
        Unary(&'static str),
        Binary(&'static str, u8),
    }
    fn apply(values: &mut Vec<i64>, op: Pending) -> Result<(), String> {
        let overflow = || "integer overflow".to_string();
        match op {
            Pending::Open => Err("unbalanced parentheses".into()),
            Pending::Unary(op) => {
                let v = values.pop().ok_or("missing operand")?;
                values.push(match op {
                    "-" => v.checked_neg().ok_or_else(overflow)?,
                    "+" => v,
                    "~" => !v,
                    _ => i64::from(v == 0),
                });
                Ok(())
            }
            Pending::Binary(op, _) => {
                let r = values.pop().ok_or("missing operand")?;
                let l = values.pop().ok_or("missing operand")?;
                let shift = || {
                    u32::try_from(r)
                        .ok()
                        .filter(|&s| s < 63)
                        .ok_or_else(overflow)
                };
                values.push(match op {
                    "*" => l.checked_mul(r).ok_or_else(overflow)?,
                    "/" => l.checked_div(r).ok_or("division by zero")?,
                    "%" => l.checked_rem(r).ok_or("division by zero")?,
                    "+" => l.checked_add(r).ok_or_else(overflow)?,
                    "-" => l.checked_sub(r).ok_or_else(overflow)?,
                    "<<" => l.checked_shl(shift()?).ok_or_else(overflow)?,
                    ">>" => l >> shift()?,
                    "&" => l & r,
                    "^" => l ^ r,
                    _ => l | r,
                });
                Ok(())
            }
        }
    }
    let mut values: Vec<i64> = Vec::new();
    let mut ops: Vec<Pending> = Vec::new();
    // Whether the next token starts an operand (so `-` is unary).
    let mut want_operand = true;
    for t in tokens {
        match t {
            Token::Num(_) | Token::Ident(_) if want_operand => {
                let v = match t {
                    Token::Num(n) => *n,
                    Token::Ident(id) => {
                        lookup(id).ok_or_else(|| format!("unknown identifier {id}"))?
                    }
                    Token::Op(_) => unreachable!("matched above"),
                };
                values.push(v);
                want_operand = false;
                while let Some(&Pending::Unary(_)) = ops.last() {
                    let op = ops.pop().unwrap_or(Pending::Open);
                    apply(&mut values, op)?;
                }
            }
            Token::Op("(") if want_operand => ops.push(Pending::Open),
            Token::Op(op @ ("-" | "+" | "~" | "!")) if want_operand => ops.push(Pending::Unary(op)),
            Token::Op(")") if !want_operand => {
                loop {
                    match ops.pop() {
                        Some(Pending::Open) => break,
                        Some(op) => apply(&mut values, op)?,
                        None => return Err("unbalanced parentheses".into()),
                    }
                }
                while let Some(&Pending::Unary(_)) = ops.last() {
                    let op = ops.pop().unwrap_or(Pending::Open);
                    apply(&mut values, op)?;
                }
            }
            Token::Op(op) if !want_operand => {
                let prec = binary_precedence(op).ok_or_else(|| format!("unexpected {op}"))?;
                while let Some(&Pending::Binary(_, p)) = ops.last() {
                    if p < prec {
                        break;
                    }
                    let top = ops.pop().unwrap_or(Pending::Open);
                    apply(&mut values, top)?;
                }
                ops.push(Pending::Binary(op, prec));
                want_operand = true;
            }
            _ => return Err(format!("unexpected {t:?}")),
        }
    }
    if want_operand {
        return Err("missing operand".into());
    }
    while let Some(op) = ops.pop() {
        apply(&mut values, op)?;
    }
    match values[..] {
        [v] => Ok(v),
        _ => Err("malformed expression".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn vendored(rel: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../vendor/postgres/pg18/src/include")
            .join(rel);
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    /// The vendored node headers, read as `gen-ast` reads them.
    fn pg18() -> Headers {
        let files = [
            "nodes/nodes.h",
            "nodes/primnodes.h",
            "nodes/parsenodes.h",
            "nodes/lockoptions.h",
            "nodes/value.h",
        ];
        let texts: Vec<(&str, String)> = files.iter().map(|f| (*f, vendored(f))).collect();
        let refs: Vec<(&str, &str)> = texts.iter().map(|(f, t)| (*f, t.as_str())).collect();
        read(&refs).unwrap()
    }

    fn field<'a>(h: &'a Headers, node: &str, name: &str) -> &'a Field {
        h.nodes[node].field(name).unwrap()
    }

    #[test]
    fn select_stmt_fields_in_declaration_order() {
        let h = pg18();
        let s = &h.nodes["SelectStmt"];
        assert_eq!(s.file, "nodes/parsenodes.h");
        let names: Vec<&str> = s.fields.iter().map(|f| f.name.as_str()).collect();
        // The order of _outSelectStmt in PostgreSQL's generated outfuncs.funcs.c.
        assert_eq!(
            names,
            [
                "distinctClause",
                "intoClause",
                "targetList",
                "fromClause",
                "whereClause",
                "groupClause",
                "groupDistinct",
                "havingClause",
                "windowClause",
                "valuesLists",
                "sortClause",
                "limitOffset",
                "limitCount",
                "limitOption",
                "lockingClause",
                "withClause",
                "op",
                "all",
                "larg",
                "rarg"
            ]
        );
        assert_eq!(field(&h, "SelectStmt", "intoClause").c_type, "IntoClause*");
        assert_eq!(field(&h, "SelectStmt", "larg").c_type, "struct SelectStmt*");
        assert_eq!(field(&h, "SelectStmt", "op").c_type, "SetOperation");
        // The comment before `typedef struct SelectStmt` is the enum's.
        assert_eq!(s.comment, None);
        let c = h.nodes["ColumnRef"].comment.as_deref().unwrap();
        assert!(
            c.starts_with("ColumnRef - specifies a reference to a column"),
            "{c}"
        );
        assert_eq!(
            field(&h, "SelectStmt", "groupDistinct").comment.as_deref(),
            Some("Is this GROUP BY DISTINCT?")
        );
    }

    #[test]
    fn node_attributes_and_field_attributes() {
        let h = pg18();
        let a = &h.nodes["A_Const"].attrs;
        assert!(a.custom_copy_equal && a.custom_read_write && a.custom_query_jumble);
        assert_eq!(field(&h, "A_Const", "val").c_type, "union ValUnion");
        assert_eq!(
            field(&h, "A_Const", "isnull").comment.as_deref(),
            Some("SQL NULL constant")
        );
        assert!(h.nodes["A_Expr"].attrs.custom_read_write);
        assert!(h.nodes["Expr"].attrs.is_abstract);
        assert!(h.nodes["Integer"].attrs.special_read_write);
        assert!(h.nodes["RawStmt"].attrs.no_query_jumble);
        assert!(h.nodes["InlineCodeBlock"].attrs.nodetag_only);
        // Declared in a file of @nodetag_only_files.
        assert!(!h.nodes["LockingClause"].attrs.nodetag_only);
        assert!(field(&h, "FuncExpr", "funcformat").has_attr("query_jumble_ignore"));
        assert_eq!(
            field(&h, "Var", "varnosyn").attrs,
            ["equal_ignore", "query_jumble_ignore"]
        );
    }

    #[test]
    fn supertypes_and_aliases() {
        let h = pg18();
        // `Expr xpr` has no fields of its own.
        let f = &h.nodes["FuncExpr"];
        assert_eq!(f.supertype, Some(("Expr".into(), "xpr".into())));
        assert_eq!(f.fields[0].name, "funcid");
        // `CreateStmt base`: outfuncs prints `:base.relation` first.
        let c = &h.nodes["CreateForeignTableStmt"];
        assert_eq!(c.supertype, Some(("CreateStmt".into(), "base".into())));
        let names: Vec<&str> = c.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names[0], "base.relation");
        assert_eq!(names[names.len() - 2..], ["servername", "options"]);
        assert_eq!(
            c.fields.len(),
            h.nodes["CreateStmt"].fields.len() + 2,
            "every CreateStmt field, then two of its own"
        );
        // typedef OpExpr DistinctExpr;
        let d = &h.nodes["DistinctExpr"];
        assert_eq!(d.alias_of.as_deref(), Some("OpExpr"));
        assert_eq!(d.fields, h.nodes["OpExpr"].fields);
        let pos = |n: &str| h.node_types.iter().position(|t| t == n).unwrap();
        assert!(pos("OpExpr") < pos("DistinctExpr") && pos("DistinctExpr") < pos("NullIfExpr"));
    }

    #[test]
    fn node_types_in_script_order() {
        let h = pg18();
        assert_eq!(h.node_types[..4], ["Node", "List", "Alias", "RangeVar"]);
        assert_eq!(
            h.node_types[h.node_types.len() - 5..],
            ["Integer", "Float", "Boolean", "String", "BitString"]
        );
        // Every node type but the two built in has its info.
        assert_eq!(h.nodes.len(), h.node_types.len() - 2);
        assert!(!h.nodes.contains_key("Node"));
    }

    #[test]
    fn enums_with_values() {
        let h = pg18();
        let values = |name: &str| -> Vec<(String, i64)> {
            h.enum_named(name)
                .unwrap()
                .variants
                .iter()
                .map(|v| (v.name.clone(), v.value))
                .collect()
        };
        let v = values("PartitionStrategy");
        assert_eq!(
            v,
            [
                ("PARTITION_STRATEGY_LIST".to_string(), i64::from(b'l')),
                ("PARTITION_STRATEGY_RANGE".to_string(), i64::from(b'r')),
                ("PARTITION_STRATEGY_HASH".to_string(), i64::from(b'h')),
            ]
        );
        let v = values("TableLikeOption");
        assert_eq!(v[3], ("CREATE_TABLE_LIKE_DEFAULTS".to_string(), 8));
        assert_eq!(v.last().unwrap().1, 0x7FFF_FFFF);
        let v = values("AggSplit");
        assert_eq!(v[1], ("AGGSPLIT_INITIAL_SERIAL".to_string(), 0x02 | 0x04));
        let v = values("PartitionRangeDatumKind");
        assert_eq!(v.iter().map(|x| x.1).collect::<Vec<_>>(), [-1, 0, 1]);
        // Implicit values count from 0.
        let v = values("SetOperation");
        assert_eq!(v[0], ("SETOP_NONE".to_string(), 0));
        assert_eq!(v[3], ("SETOP_EXCEPT".to_string(), 3));
        // The NodeTag enum `#include`s its body.
        assert_eq!(values("NodeTag"), [("T_Invalid".to_string(), 0)]);
        assert_eq!(
            h.enum_named("LockWaitPolicy").unwrap().variants[0]
                .comment
                .as_deref(),
            Some("Wait for the lock to become available (default behavior)")
        );
    }

    #[test]
    fn defines() {
        let h = pg18();
        assert_eq!(h.define_value("FRAMEOPTION_EXCLUDE_TIES"), Some(0x20000));
        assert_eq!(
            h.define_value("FRAMEOPTION_DEFAULTS"),
            Some(0x00002 | 0x00020 | 0x00400)
        );
        assert_eq!(
            h.define_value("FKCONSTR_ACTION_CASCADE"),
            Some(i64::from(b'c'))
        );
        assert_eq!(h.define_value("ACL_CREATE_TEMP"), Some(1 << 10));
        assert_eq!(h.define_value("INNER_VAR"), Some(-1));
        assert_eq!(h.define_value("FETCH_ALL"), Some(i64::MAX));
        assert_eq!(h.define_value("NUM_MERGE_MATCH_KINDS"), Some(3));
        // Not constants: function-like, empty, or text.
        assert_eq!(h.define_value("IsA"), None);
        assert_eq!(h.define_value("PARSENODES_H"), None);
        assert!(h.defines.iter().all(|d| d.name != "castNode"));
        // gram.y's prologue.
        let gram = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../vendor/postgres/pg18/src/backend/parser/gram.y");
        let d = super::defines("gram.y", &std::fs::read_to_string(gram).unwrap());
        let cas = d.iter().find(|d| d.name == "CAS_NOT_VALID").unwrap();
        assert_eq!(eval_define(&cas.name, &d, &|_| None), Ok(0x10));
    }

    #[test]
    fn evaluator() {
        let none = |_: &str| None;
        assert_eq!(eval("1 << 3 | 1", none), Ok(9));
        assert_eq!(eval("-(2 + 3) * 4", none), Ok(-20));
        assert_eq!(eval("~0 & 0xff", none), Ok(255));
        assert_eq!(eval("'\\0'", none), Ok(0));
        assert_eq!(eval("0x7FFFFFFFL", none), Ok(0x7FFF_FFFF));
        assert_eq!(eval("010", none), Ok(8));
        assert_eq!(eval("X + 1", |id: &str| (id == "X").then_some(41)), Ok(42));
        assert!(eval("Y", none).is_err());
        assert!(eval("(1", none).is_err());
        assert!(eval("1 +", none).is_err());
        assert!(eval("1 << 70", none).is_err());
        assert!(eval("\"text\"", none).is_err());
    }

    #[test]
    fn perl_line_patterns() {
        let m = match_field("\tList\t   *targetList;").unwrap();
        assert_eq!((m.c_type, m.name), ("List\t   *", "targetList"));
        let m = match_field("\tchar\t   *name pg_node_attr(query_jumble_ignore);").unwrap();
        assert_eq!((m.name, m.attrs), ("name", Some("query_jumble_ignore")));
        let m = match_field("\tint\t\tvals[3] pg_node_attr(array_size(x), copy_as(0));").unwrap();
        assert_eq!(
            (m.name, m.array, m.attrs),
            ("vals", Some("[3]"), Some("array_size(x), copy_as(0)"))
        );
        // One word is a type without a name: the script dies on it.
        let m = match_field("  x;").unwrap();
        assert_eq!((m.c_type, m.name), (" ", "x"));
        assert!(match_field("\tint a").is_none());
        assert_eq!(
            match_member("\tCreateStmt\tbase;"),
            Some(("CreateStmt", "base"))
        );
        assert_eq!(match_member("\tList *x;"), None);
        assert!(is_node_tag_line("\tNodeTag\t\ttype;"));
        assert!(!is_node_tag_line("\tNodeTagtype;"));
        assert!(is_struct_end("} SelectStmt;", "SelectStmt"));
        assert!(is_struct_end("};", "SelectStmt"));
        assert!(!is_struct_end("} Other;", "SelectStmt"));
        assert_eq!(
            match_attr_line("\tpg_node_attr(abstract)"),
            Some("abstract")
        );
        assert_eq!(match_attr_line("\tpg_node_attr(a,\tb)"), None);
        assert_eq!(
            match_function_pointer("\tvoid\t\t(*fn) (int a) pg_node_attr(read_write_ignore);"),
            Some(("fn", Some("read_write_ignore")))
        );
    }

    #[test]
    fn errors_name_file_and_line() {
        let bad = "typedef struct Foo\n{\n\tNodeTag\t\ttype;\n\tint\t\tx[];\n} Foo;\n";
        let e = read(&[("nodes/parsenodes.h", bad)]).unwrap_err();
        assert_eq!(e, "nodes/parsenodes.h:4: could not parse \"\tint\t\tx[];\"");
        // As in the script, a declaration without `;` swallows the closing
        // brace, so the struct never ends.
        let bad = "typedef struct Foo\n{\n\tNodeTag\t\ttype;\n\twhat is this\n} Foo;\n";
        let e = read(&[("nodes/parsenodes.h", bad)]).unwrap_err();
        assert_eq!(
            e,
            "nodes/parsenodes.h:1: could not find closing brace for struct \"Foo\""
        );
        let bad = "typedef struct Foo\n{\n\tpg_node_attr(fancy)\n\tNodeTag\t\ttype;\n} Foo;\n";
        let e = read(&[("nodes/parsenodes.h", bad)]).unwrap_err();
        assert_eq!(e, "nodes/parsenodes.h:3: unrecognized attribute \"fancy\"");
        let bad = "typedef struct Foo\n{\n\tNodeTag\t\ttype;\n";
        let e = read(&[("nodes/parsenodes.h", bad)]).unwrap_err();
        assert!(e.contains("could not find closing brace"), "{e}");
        let e = read(&[("nodes/value.h", ""), ("nodes/nodes.h", "")]).unwrap_err();
        assert!(e.contains("out of order"), "{e}");
    }

    #[test]
    fn comments_are_stripped_line_preserving() {
        let s = strip_comments("a /* one\n * two */ b\n/* three */\nc /* open");
        assert_eq!(s.content, "a \n b\n\nc /* open");
        assert_eq!(s.comments.len(), 2);
        assert_eq!((s.comments[0].first, s.comments[0].last), (1, 2));
        assert_eq!(s.comments[0].text, "one\ntwo");
        assert_eq!(s.comment_ending_on(3), Some("three"));
    }
}
