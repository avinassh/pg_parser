//! The reader: node text back into a tree, so the writer can be tested on
//! trees PostgreSQL built, before the parser's actions exist. The oracle
//! prints a tree, the reader builds the same tree in an [`Ast`], and the
//! writer has to print that back byte for byte.
//!
//! It ports the raw-tree part of read.c's `nodeRead` (L319-L511) and of
//! readfuncs.c (`parseNodeString` L572-L589, the `READ_*` macros L45-L185,
//! `_readBoolExpr` L286-L307, `_readA_Const` L309-L350, `_readA_Expr`
//! L447-L534), as `stringToNodeWithLocations` (read.c L97-L101) runs them:
//! locations are read, not reset to -1. Both files are vendored, in
//! `vendor/postgres/pg18/src/backend/nodes/`. Like the writer, it keeps its
//! own stack, so any depth reads in constant native stack.
//!
//! C trusts the text: the `READ_*` macros skip a field's name without
//! looking at it and take numbers with `atoi`. This reader is strict
//! instead, so that a text it accepts is one the writer has to reproduce:
//!
//! * a label must be one of a node type that outfuncs.c writes with fields
//!   (`NODES`, `Generated` or `Custom`);
//! * the field names must be exactly the next ones in `NODES[tag].fields`
//!   order, `read_write_ignore` fields left out, and `}` must follow the
//!   last;
//! * a value must fit its field: `true` or `false` for a bool, a decimal
//!   integer within the field's type, a C value of the enum, a `T` node for
//!   a `T *` field, a list or `<>` for a `List *` field;
//! * `()` (outfuncs.c writes an empty list as `<>`), integer, OID and XID
//!   lists and bitmapsets (`(i 1 2)`, ...; raw trees hold none) are
//!   errors, and so is anything after the value.

use std::collections::HashMap;
use std::fmt;
use std::sync::OnceLock;

use pg_ast::meta::{FieldKind, NodeMeta, WriteKind};
use pg_ast::{AConst, AExprKind, Ast, BitString, Boolean, Float, Integer, ListId, Loc};
use pg_ast::{NODES, NodeId, NodeTag, PgString, StrId, Value};

use crate::fields::{Field, Fields};
use crate::token::{Token, TokenType, Tokens, debackslash, token_type};
use crate::{generated, list, special};

/// Why a text could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadError {
    /// Byte offset of the token where reading stopped (the text's length
    /// if it ended too early).
    pub at: usize,
    pub message: String,
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "byte {}: {}", self.at, self.message)
    }
}

impl std::error::Error for ReadError {}

/// `stringToNodeWithLocations(text)`: the node, list (as a `List` node),
/// value node or NULL that `text` holds, built in `ast`.
pub fn read_node(ast: &mut Ast, text: &str) -> Result<Option<NodeId>, ReadError> {
    Ok(match Reader::new(ast, text).read()? {
        Got::Null => None,
        Got::Node(id) => Some(id),
        Got::List(l) => ast.list_node(l),
    })
}

/// Read a `List *`, as the oracle prints `raw_parser`'s list of `RawStmt`:
/// `(...)`, or `<>` for NIL.
pub fn read_list(ast: &mut Ast, text: &str) -> Result<ListId, ReadError> {
    let mut reader = Reader::new(ast, text);
    if let Some(t) = reader.tokens.peek() {
        if !t.is_null() && !t.is("(") {
            return Err(error(
                t.start,
                format!("expected a list, found {}", t.show()),
            ));
        }
    }
    match reader.read()? {
        Got::Null => Ok(ListId::NIL),
        Got::List(l) => Ok(l),
        // Not reached: a text that starts with `(` or `<>` reads as one
        // of the above.
        Got::Node(_) => Err(error(0, "expected a list".into())),
    }
}

fn error(at: usize, message: String) -> ReadError {
    ReadError { at, message }
}

/// A value read completely.
#[derive(Clone, Copy, Debug)]
enum Got {
    Null,
    Node(NodeId),
    List(ListId),
}

/// The work stack.
#[derive(Clone, Copy)]
enum Frame {
    /// After `{LABEL`, at `at`: field `field` is next. The fields read so
    /// far are `values[base..]`.
    Node {
        meta: &'static NodeMeta,
        at: usize,
        field: usize,
        base: usize,
    },
    /// After `(`, at `at`: the elements read so far are `elems[base..]`.
    List { at: usize, base: usize },
}

struct Reader<'t, 'a> {
    ast: &'a mut Ast,
    tokens: Tokens<'t>,
    frames: Vec<Frame>,
    /// The fields of the nodes being read, and where each was read.
    values: Vec<Field>,
    value_at: Vec<usize>,
    /// The elements of the lists being read.
    elems: Vec<Option<NodeId>>,
}

/// Labels of the node types read field by field (`parseNodeString`'s
/// `MATCH`es, readfuncs.switch.c). `A_CONST` is read by hand.
fn labels() -> &'static HashMap<&'static [u8], &'static NodeMeta> {
    static LABELS: OnceLock<HashMap<&'static [u8], &'static NodeMeta>> = OnceLock::new();
    LABELS.get_or_init(|| {
        NODES
            .iter()
            .filter(|m| matches!(m.write, WriteKind::Generated | WriteKind::Custom))
            .filter(|m| m.tag != NodeTag::AConst)
            .map(|m| (m.label.as_bytes(), m))
            .collect()
    })
}

impl<'t, 'a> Reader<'t, 'a> {
    fn new(ast: &'a mut Ast, text: &'t str) -> Self {
        Reader {
            ast,
            tokens: Tokens::new(text.as_bytes()),
            frames: Vec::new(),
            values: Vec::new(),
            value_at: Vec::new(),
            elems: Vec::new(),
        }
    }

    /// The next token; at the end of the text, an error saying what was
    /// expected.
    fn next(&mut self, expected: &str) -> Result<Token<'t>, ReadError> {
        self.tokens.next().ok_or_else(|| {
            error(
                self.tokens.text().len(),
                format!("the text ends where {expected} should be"),
            )
        })
    }

    /// Read the whole text: one value and nothing after it.
    fn read(&mut self) -> Result<Got, ReadError> {
        let first = self.next("a node")?;
        let mut done = self.start_value(first)?;
        loop {
            if let Some((got, at)) = done.take() {
                if self.frames.is_empty() {
                    if let Some(t) = self.tokens.next() {
                        return Err(error(
                            t.start,
                            format!("{} after the end of the node", t.show()),
                        ));
                    }
                    return Ok(got);
                }
                self.deliver(got, at)?;
            }
            done = self.step()?;
        }
    }

    /// Continue the innermost node or list by one field or element.
    /// Returns a value when that completes one.
    fn step(&mut self) -> Result<Option<(Got, usize)>, ReadError> {
        let Some(&frame) = self.frames.last() else {
            return Err(error(self.tokens.pos(), "nothing to continue".into()));
        };
        match frame {
            Frame::List { at, base } => {
                let t = self.next("the rest of a list")?;
                if !t.is(")") {
                    return self.start_value(t);
                }
                self.frames.pop();
                let l = list::make(self.ast, &self.elems[base..])
                    .map_err(|e| error(at, e.to_string()))?;
                self.elems.truncate(base);
                Ok(Some((Got::List(l), at)))
            }
            Frame::Node {
                meta,
                at,
                field,
                base,
            } => self.node_field(meta, at, field, base),
        }
    }

    /// Read field `field` of the node `meta` being read, or its `}`.
    fn node_field(
        &mut self,
        meta: &'static NodeMeta,
        at: usize,
        field: usize,
        base: usize,
    ) -> Result<Option<(Got, usize)>, ReadError> {
        let Some(f) = meta.fields.get(field) else {
            let t = self.next("the '}' of a node")?;
            if !t.is("}") {
                return Err(error(
                    t.start,
                    format!(
                        "expected '}}' after the last field of {{{}, found {}",
                        meta.label,
                        t.show()
                    ),
                ));
            }
            self.frames.pop();
            let made = generated::make(self.ast, meta.tag, Fields(&self.values[base..]));
            let id = made.map_err(|e| {
                let at = e.field.map_or(at, |i| self.value_at[base + i]);
                let name = e.field.and_then(|i| meta.fields.get(i));
                let name = name.map_or(String::new(), |f| format!(" :{}", f.c_name));
                error(at, format!("{{{}{name}: {}", meta.label, e.message))
            })?;
            self.values.truncate(base);
            self.value_at.truncate(base);
            return Ok(Some((Got::Node(id), at)));
        };
        if f.write.is_none() {
            self.push_value(Field::zero(f.kind), self.tokens.pos());
            return Ok(None);
        }
        if meta.write == WriteKind::Custom {
            if let Some((v, at)) = self.custom_field(meta.tag, f.c_name)? {
                self.push_value(v, at);
                return Ok(None);
            }
        }
        let name = self.next("a field name")?;
        if name.bytes.first() != Some(&b':') || &name.bytes[1..] != f.c_name.as_bytes() {
            return Err(error(
                name.start,
                format!(
                    "expected :{} in {{{}, found {}",
                    f.c_name,
                    meta.label,
                    name.show()
                ),
            ));
        }
        let t = self.next("a field's value")?;
        match f.kind {
            FieldKind::Node | FieldKind::NodeOf(_) | FieldKind::List => self.start_value(t),
            kind => {
                let v = self.scalar(kind, t)?;
                self.push_value(v, t.start);
                Ok(None)
            }
        }
    }

    /// Record the next field of the innermost node.
    fn push_value(&mut self, v: Field, at: usize) {
        self.values.push(v);
        self.value_at.push(at);
        if let Some(Frame::Node { field, .. }) = self.frames.last_mut() {
            *field += 1;
        }
    }

    /// Hand a complete value to the node or list that holds it.
    fn deliver(&mut self, got: Got, at: usize) -> Result<(), ReadError> {
        match self.frames.last().copied() {
            Some(Frame::List { .. }) => {
                let element = match got {
                    Got::Null => None,
                    Got::Node(id) => Some(id),
                    Got::List(l) => self.ast.list_node(l),
                };
                self.elems.push(element);
                Ok(())
            }
            Some(Frame::Node { meta, field, .. }) => {
                let kind = meta.fields.get(field).map(|f| f.kind);
                let v = match (kind, got) {
                    // A `T *` field's type is checked by `make`.
                    (Some(FieldKind::Node | FieldKind::NodeOf(_)), Got::Null) => Field::Node(None),
                    (Some(FieldKind::Node | FieldKind::NodeOf(_)), Got::Node(id)) => {
                        Field::Node(Some(id))
                    }
                    (Some(FieldKind::Node | FieldKind::NodeOf(_)), Got::List(l)) => {
                        Field::Node(self.ast.list_node(l))
                    }
                    (Some(FieldKind::List), Got::Null) => Field::List(ListId::NIL),
                    (Some(FieldKind::List), Got::List(l)) => Field::List(l),
                    // A node in a `List *` field. (Scalars never get here:
                    // `node_field` reads them itself.)
                    _ => {
                        let name = meta.fields.get(field).map_or("?", |f| f.c_name);
                        return Err(error(
                            at,
                            format!("{{{} :{name} holds a list or <>, not a node", meta.label),
                        ));
                    }
                };
                self.push_value(v, at);
                Ok(())
            }
            None => Err(error(at, "no node or list to hold the value".into())),
        }
    }

    /// `nodeRead` on a value's first token `t`. A node or list pushes a
    /// frame and returns `None`; anything else is complete.
    fn start_value(&mut self, t: Token<'t>) -> Result<Option<(Got, usize)>, ReadError> {
        if t.is_null() {
            return Ok(Some((Got::Null, t.start)));
        }
        match token_type(t.bytes) {
            TokenType::LeftBrace => self.start_node(t.start),
            TokenType::LeftParen => {
                if let Some(n) = self.tokens.peek() {
                    if n.is(")") {
                        return Err(error(
                            t.start,
                            "() is never written: outfuncs.c writes an empty list as <>".into(),
                        ));
                    }
                    // read.c L358-L443: `(i`, `(o`, `(x` and `(b` start
                    // integer, OID and XID lists and bitmapsets.
                    if matches!(n.bytes, b"i" | b"o" | b"x" | b"b") {
                        return Err(error(
                            t.start,
                            format!(
                                "({} ...: raw parse trees hold no integer, OID or XID lists \
                                 and no bitmapsets",
                                n.show()
                            ),
                        ));
                    }
                }
                self.frames.push(Frame::List {
                    at: t.start,
                    base: self.elems.len(),
                });
                Ok(None)
            }
            TokenType::RightParen => Err(error(t.start, "unexpected right parenthesis".into())),
            _ => match self.value(t)? {
                Some(v) => {
                    let id = match v {
                        Value::Integer(x) => self.ast.alloc(x).node(),
                        Value::Float(x) => self.ast.alloc(x).node(),
                        Value::Boolean(x) => self.ast.alloc(x).node(),
                        Value::String(x) => self.ast.alloc(x).node(),
                        Value::BitString(x) => self.ast.alloc(x).node(),
                    };
                    Ok(Some((Got::Node(id), t.start)))
                }
                None => Err(error(
                    t.start,
                    format!("unrecognized token: \"{}\"", t.show()),
                )),
            },
        }
    }

    /// After `{` at `at`: `parseNodeString`.
    fn start_node(&mut self, at: usize) -> Result<Option<(Got, usize)>, ReadError> {
        let label = self.next("a node label")?;
        if label.is("A_CONST") {
            return self.read_a_const(at).map(Some);
        }
        let Some(&meta) = labels().get(label.bytes) else {
            return Err(error(
                label.start,
                format!("badly formatted node string \"{}\"", label.show()),
            ));
        };
        self.frames.push(Frame::Node {
            meta,
            at,
            field: 0,
            base: self.values.len(),
        });
        Ok(None)
    }

    /// `_readA_Const`, after `{A_CONST`.
    fn read_a_const(&mut self, at: usize) -> Result<(Got, usize), ReadError> {
        let t = self.next("NULL or :val")?;
        let val = if t.is("NULL") {
            None
        } else if t.is(":val") {
            let v = self.next("the value of an A_Const")?;
            match self.value(v)? {
                Some(value) => Some(value),
                None => {
                    return Err(error(
                        v.start,
                        format!("{{A_CONST :val holds a value node, not {}", v.show()),
                    ));
                }
            }
        } else {
            return Err(error(
                t.start,
                format!("expected NULL or :val in {{A_CONST, found {}", t.show()),
            ));
        };
        let name = self.next(":location")?;
        if !name.is(":location") {
            return Err(error(
                name.start,
                format!("expected :location in {{A_CONST, found {}", name.show()),
            ));
        }
        let t = self.next("a location")?;
        let location = integer(t).and_then(|v| {
            i32::try_from(v).map_err(|_| error(t.start, format!("{v} is not a location")))
        })?;
        let end = self.next("the '}' of an A_Const")?;
        if !end.is("}") {
            return Err(error(
                end.start,
                format!(
                    "expected '}}' after the last field of {{A_CONST, found {}",
                    end.show()
                ),
            ));
        }
        let id = self.ast.alloc(AConst {
            val,
            location: Loc(location),
        });
        Ok((Got::Node(id.node()), at))
    }

    /// `nodeRead`'s value tokens (`T_Integer` .. `T_BitString`, read.c
    /// L477-L503); `None` for any other token.
    fn value(&mut self, t: Token<'t>) -> Result<Option<Value>, ReadError> {
        if t.is_null() {
            return Ok(None);
        }
        Ok(Some(match token_type(t.bytes) {
            TokenType::Integer(ival) => Value::Integer(Integer { ival }),
            TokenType::Float => Value::Float(Float {
                fval: self.push_str(t.bytes, t.start)?,
            }),
            TokenType::Boolean(boolval) => Value::Boolean(Boolean { boolval }),
            TokenType::String => {
                let inner = debackslash(&t.bytes[1..t.bytes.len() - 1]);
                Value::String(PgString {
                    sval: self.push_str(&inner, t.start)?,
                })
            }
            TokenType::BitString => Value::BitString(BitString {
                bsval: self.push_str(&debackslash(t.bytes), t.start)?,
            }),
            _ => return Ok(None),
        }))
    }

    fn push_str(&mut self, bytes: &[u8], at: usize) -> Result<StrId, ReadError> {
        let s = std::str::from_utf8(bytes)
            .map_err(|e| error(at, format!("a string that is not UTF-8: {e}")))?;
        self.ast
            .strs_mut()
            .push(s)
            .map_err(|e| error(at, e.to_string()))
    }

    /// The custom readers' fields: `_readA_Expr`'s keyword (or `:name`
    /// directly for `AEXPR_OP`) and `_readBoolExpr`'s word. `None` for a
    /// field read as usual.
    fn custom_field(
        &mut self,
        tag: NodeTag,
        c_name: &str,
    ) -> Result<Option<(Field, usize)>, ReadError> {
        match (tag, c_name) {
            (NodeTag::AExpr, "kind") => {
                let Some(t) = self.tokens.peek() else {
                    return Err(error(
                        self.tokens.text().len(),
                        "the text ends inside {A_EXPR".into(),
                    ));
                };
                let kind = if t.is(":name") {
                    // `:name` is the next field's; leave it.
                    AExprKind::AexprOp
                } else {
                    self.tokens.next();
                    special::a_expr_kind(t.bytes).ok_or_else(|| {
                        error(
                            t.start,
                            format!("unrecognized A_Expr kind: \"{}\"", t.show()),
                        )
                    })?
                };
                Ok(Some((Field::Int(kind as i64), t.start)))
            }
            (NodeTag::BoolExpr, "boolop") => {
                let name = self.next(":boolop")?;
                if !name.is(":boolop") {
                    return Err(error(
                        name.start,
                        format!("expected :boolop in {{BOOLEXPR, found {}", name.show()),
                    ));
                }
                let t = self.next("a boolop")?;
                let op = special::bool_expr_type(t.bytes).ok_or_else(|| {
                    error(t.start, format!("unrecognized boolop \"{}\"", t.show()))
                })?;
                Ok(Some((Field::Int(op as i64), t.start)))
            }
            _ => Ok(None),
        }
    }

    /// A field that is not a node or list, by its kind.
    fn scalar(&mut self, kind: FieldKind, t: Token<'t>) -> Result<Field, ReadError> {
        Ok(match kind {
            FieldKind::Str => Field::Str(self.nullable_string(t)?),
            FieldKind::Bool => match t.bytes {
                b"true" => Field::Bool(true),
                b"false" => Field::Bool(false),
                _ => {
                    return Err(error(
                        t.start,
                        format!("expected true or false, found {}", t.show()),
                    ));
                }
            },
            // READ_CHAR_FIELD (readfuncs.c L96-L100): `<>` is NUL, `\c`
            // is c.
            FieldKind::Char => Field::Char(match t.bytes {
                b"<>" => 0,
                [c] | [b'\\', c] => *c,
                _ => {
                    return Err(error(
                        t.start,
                        format!("expected one character, found {}", t.show()),
                    ));
                }
            }),
            FieldKind::Loc
            | FieldKind::I16
            | FieldKind::U16
            | FieldKind::I32
            | FieldKind::U32
            | FieldKind::I64
            | FieldKind::Enum(_) => Field::Int(integer(t)?),
            // gen-node-text refuses them: raw trees have none.
            FieldKind::U64 | FieldKind::F64 => {
                return Err(error(
                    t.start,
                    "uint64 and double fields are not supported".into(),
                ));
            }
            FieldKind::Node | FieldKind::NodeOf(_) | FieldKind::List => {
                return Err(error(t.start, "a node field read as a scalar".into()));
            }
        })
    }

    /// `nullable_string` (readfuncs.c L187-L198): `<>` is NULL, `""` the
    /// empty string, anything else loses its protective backslashes.
    fn nullable_string(&mut self, t: Token<'t>) -> Result<Option<StrId>, ReadError> {
        match t.bytes {
            b"<>" => Ok(None),
            b"\"\"" => self.push_str(b"", t.start).map(Some),
            b"(" | b")" | b"{" | b"}" => Err(error(
                t.start,
                format!("expected a string, found {}", t.show()),
            )),
            _ => self.push_str(&debackslash(t.bytes), t.start).map(Some),
        }
    }
}

/// A decimal integer, as `%d`, `%u` and `%ld` write it.
fn integer(t: Token<'_>) -> Result<i64, ReadError> {
    let digits = t.bytes.strip_prefix(b"-").unwrap_or(t.bytes);
    let ok = !digits.is_empty() && digits.iter().all(u8::is_ascii_digit);
    ok.then(|| std::str::from_utf8(t.bytes).ok()?.parse::<i64>().ok())
        .flatten()
        .ok_or_else(|| error(t.start, format!("expected an integer, found {}", t.show())))
}

#[cfg(test)]
mod tests {
    use pg_ast::{Ast, ListId, NodeTag};

    use super::{ReadError, read_list, read_node};
    use crate::{list_to_string, node_to_string};

    /// Read `text` as a node and write it again.
    fn round_trip(text: &str) -> String {
        let mut ast = Ast::new("");
        let node = read_node(&mut ast, text).unwrap_or_else(|e| panic!("{text}: {e}"));
        node_to_string(&ast, node)
    }

    fn fails(text: &str) -> ReadError {
        let mut ast = Ast::new("");
        match read_node(&mut ast, text) {
            Ok(n) => panic!("{text} read as {}", node_to_string(&ast, n)),
            Err(e) => e,
        }
    }

    #[test]
    fn reads_what_the_writer_writes() {
        for text in [
            "<>",
            "1",
            "-1",
            "1.5",
            // nodeTokenType's strtoint sees `2147483648` without its sign
            // and finds it out of range: a Float (read.c L255-L274).
            "-2147483648",
            "true",
            "\"\"",
            "\"a\\ b\\(c\\)\"",
            "b101",
            "x1F",
            "(<>)",
            "(<> -1)",
            "((1 2) <> (\"a\"))",
            "{A_STAR}",
            "{A_CONST NULL :location 7}",
            "{A_CONST :val \"x\" :location -1}",
            "{A_EXPR IN :name (\"=\") :lexpr 1 :rexpr (1 2) :rexpr_list_start 3 \
             :rexpr_list_end 9 :location 2}",
            "{A_EXPR :name (\"+\") :lexpr 1 :rexpr 2 :rexpr_list_start -1 \
             :rexpr_list_end -1 :location 2}",
            "{BOOLEXPR :boolop not :args (true) :location 0}",
            "{RANGEVAR :catalogname <> :schemaname s :relname \\1a :inh true \
             :relpersistence \\( :alias {ALIAS :aliasname a :colnames (\"b\")} :location 3}",
        ] {
            assert_eq!(round_trip(text), text);
        }
        let mut ast = Ast::new("");
        assert_eq!(read_list(&mut ast, "<>"), Ok(ListId::NIL));
        let l = read_list(&mut ast, "({A_STAR} <>)").unwrap();
        assert_eq!(list_to_string(&ast, l), "({A_STAR} <>)");
        let n = read_node(&mut ast, "(1)").unwrap().unwrap();
        assert_eq!(ast.tag(n), NodeTag::List);
    }

    #[test]
    fn structure_errors() {
        let cases: &[(&str, usize, &str)] = &[
            ("", 0, "the text ends where a node should be"),
            ("{FOO}", 1, "badly formatted node string \"FOO\""),
            (
                "{ALIAS :aliasname a",
                19,
                "the text ends where a field name should be",
            ),
            (
                "{ALIAS :colnames <> :aliasname a}",
                7,
                "expected :aliasname in {ALIAS, found :colnames",
            ),
            (
                "{ALIAS :aliasname a :colnames <> :x 1}",
                33,
                "expected '}' after the last field of {ALIAS, found :x",
            ),
            ("<> <>", 3, "<> after the end of the node"),
            ("1)", 1, ") after the end of the node"),
            (")", 0, "unexpected right parenthesis"),
            (
                "()",
                0,
                "() is never written: outfuncs.c writes an empty list as <>",
            ),
            (
                "(i 1 2)",
                0,
                "(i ...: raw parse trees hold no integer, OID or XID lists and no bitmapsets",
            ),
            (
                "(b)",
                0,
                "(b ...: raw parse trees hold no integer, OID or XID lists and no bitmapsets",
            ),
            (
                "(1 2",
                4,
                "the text ends where the rest of a list should be",
            ),
            ("foo", 0, "unrecognized token: \"foo\""),
            ("}", 0, "unrecognized token: \"}\""),
        ];
        for &(text, at, message) in cases {
            assert_eq!(
                fails(text),
                ReadError {
                    at,
                    message: message.into()
                },
                "{text}"
            );
        }
        let mut ast = Ast::new("");
        let e = read_list(&mut ast, "{A_STAR}").unwrap_err();
        assert_eq!((e.at, e.message.as_str()), (0, "expected a list, found {"));
    }

    #[test]
    fn values_must_fit_their_fields() {
        let alias = |colnames: &str| format!("{{ALIAS :aliasname a :colnames {colnames}}}");
        let range_var = |field: &str, value: &str| {
            let text = "{RANGEVAR :catalogname <> :schemaname <> :relname t :inh true \
                        :relpersistence p :alias <> :location 3}";
            let from = text.find(&format!(":{field} ")).unwrap() + field.len() + 2;
            let to = from + text[from..].find(' ').unwrap_or(text.len() - from - 1);
            format!("{}{value}{}", &text[..from], &text[to..])
        };
        let cases: Vec<(String, &str)> = vec![
            (
                alias("{A_STAR}"),
                "{ALIAS :colnames holds a list or <>, not a node",
            ),
            (
                alias("1"),
                "{ALIAS :colnames holds a list or <>, not a node",
            ),
            (range_var("inh", "1"), "expected true or false, found 1"),
            (
                range_var("relpersistence", "pp"),
                "expected one character, found pp",
            ),
            (range_var("location", "x"), "expected an integer, found x"),
            (
                range_var("location", "2147483648"),
                "{RANGEVAR :location: 2147483648 is out of range for i32",
            ),
            (range_var("relname", "("), "expected a string, found ("),
            (
                range_var("alias", "{A_STAR}"),
                "{RANGEVAR :alias: expected {ALIAS, found A_STAR",
            ),
            (
                range_var("alias", "1"),
                "{RANGEVAR :alias: expected {ALIAS, found INTEGER",
            ),
            (
                "{DEFELEM :defnamespace <> :defname o :arg <> :defaction 9 :location 0}".into(),
                "{DEFELEM :defaction: 9 is not a value of DefElemAction",
            ),
            (
                "{A_CONST :val {A_STAR} :location 1}".into(),
                "{A_CONST :val holds a value node, not {",
            ),
            (
                "{A_CONST :location 1}".into(),
                "expected NULL or :val in {A_CONST, found :location",
            ),
            (
                "{A_CONST NULL :location 1 :x}".into(),
                "expected '}' after the last field of {A_CONST, found :x",
            ),
            (
                "{A_EXPR FOO :name <>}".into(),
                "unrecognized A_Expr kind: \"FOO\"",
            ),
            (
                "{BOOLEXPR :boolop xor :args <> :location 0}".into(),
                "unrecognized boolop \"xor\"",
            ),
        ];
        for (text, message) in cases {
            assert_eq!(fails(&text).message, message, "{text}");
        }
    }

    #[test]
    fn errors_point_at_the_value() {
        let text = "{ALIAS :aliasname a :colnames {A_STAR}}";
        assert_eq!(fails(text).at, text.find("{A_STAR").unwrap());
        let text = "{RANGEVAR :catalogname <> :schemaname <> :relname t :inh true \
                    :relpersistence p :alias {A_STAR} :location 3}";
        assert_eq!(fails(text).at, text.find("{A_STAR").unwrap());
    }

    #[test]
    fn a_backslash_before_a_multibyte_character() {
        // debackslash drops the backslash alone, so a string read from a
        // `&str` is UTF-8 again: `push_str`'s check cannot fail on it.
        assert_eq!(
            round_trip("{ALIAS :aliasname \\ä :colnames <>}"),
            "{ALIAS :aliasname ä :colnames <>}"
        );
    }
}
