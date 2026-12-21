//! The writer: `outNode` (outfuncs.c L729-L772), the generated `_out`
//! functions and `_outList` (L280-L319), with an explicit stack instead of
//! recursion (decision D21).
//!
//! A generated `_outX` is `WRITE_NODE_TYPE(label)` and one macro per field
//! (gen_node_support.pl L917-L1200). Here that is one loop over
//! `NODES[tag].fields`: each field `i` is fetched with the generated
//! `get`, and written as its macro does (outfuncs.c L42-L142). Every macro
//! writes ` :name ` and then the value; the value's text depends only on
//! the field's Rust shape:
//!
//! | Shape | Macros | Text |
//! |---|---|---|
//! | node, list | `WRITE_NODE_FIELD` | `outNode` |
//! | string | `WRITE_STRING_FIELD` | `outToken` |
//! | bool | `WRITE_BOOL_FIELD` | `true`, `false` |
//! | char | `WRITE_CHAR_FIELD` | `outChar` |
//! | integer | `WRITE_INT_FIELD`, `UINT`, `INT64`, `OID`, `LONG`, `ENUM`, `LOCATION` | decimal (`%d`, `%u`, `%ld`, ...) |
//!
//! `read_write_ignore` fields are skipped, and locations are written as
//! they are (`write_location_fields` is true in
//! `nodeToStringWithLocations`, L810-L814).
//!
//! When a field holds a child, the writer pushes "the rest of this node"
//! and then the child, and returns to the loop. So the native stack stays
//! flat however deep the tree is; the work stack grows by one frame per
//! level instead.

use std::io::Write as _;

use pg_ast::meta::{NodeMeta, WriteKind};
use pg_ast::{Ast, List, ListId, NodeId};

use crate::fields::Field;
use crate::{generated, list, special, token};

/// Something to write: what a `Node *` or a `List *` holds.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Item {
    Node(Option<NodeId>),
    List(ListId),
}

/// The work stack.
enum Frame {
    /// Write this next.
    Item(Item),
    /// Write a node's fields from field `next` on, then `}`.
    Fields {
        id: NodeId,
        meta: &'static NodeMeta,
        next: usize,
    },
    /// Write a list's elements from element `next` on, then `)`.
    Elements { list: ListId, next: usize },
}

/// `outNode(str, item)`.
pub(crate) fn out_node(out: &mut Vec<u8>, ast: &Ast, item: Item) {
    let mut stack = vec![Frame::Item(item)];
    while let Some(frame) = stack.pop() {
        match frame {
            Frame::Item(Item::Node(None)) => out.extend_from_slice(b"<>"),
            Frame::Item(Item::Node(Some(id))) => start_node(out, ast, id, &mut stack),
            Frame::Item(Item::List(l)) => start_list(out, ast, l, &mut stack),
            Frame::Fields { id, meta, next } => fields(out, ast, id, meta, next, &mut stack),
            Frame::Elements { list, next } => elements(out, ast, list, next, &mut stack),
        }
    }
}

/// `outNode` for a non-NULL node (L737-L771).
fn start_node(out: &mut Vec<u8>, ast: &Ast, id: NodeId, stack: &mut Vec<Frame>) {
    if let Some(l) = ast.try_get::<List>(id) {
        // `(Node *) list`: a list where C has a `Node *`.
        start_list(out, ast, l.items, stack);
        return;
    }
    if special::out_special(out, ast, id) {
        return;
    }
    let meta = ast.tag(id).meta();
    out.push(b'{');
    match meta.write {
        WriteKind::Generated | WriteKind::Custom => {
            // WRITE_NODE_TYPE (L43-L44).
            out.extend_from_slice(meta.label.as_bytes());
            stack.push(Frame::Fields { id, meta, next: 0 });
        }
        // outNode's `default:` (L760-L768) warns and writes nothing
        // between the braces. No raw-tree type gets here: gen-node-text
        // refuses to generate for one.
        WriteKind::Special | WriteKind::None => out.push(b'}'),
    }
}

/// Fields `next..` of a node, until one holds a child.
fn fields(
    out: &mut Vec<u8>,
    ast: &Ast,
    id: NodeId,
    meta: &'static NodeMeta,
    mut next: usize,
    stack: &mut Vec<Frame>,
) {
    while let Some(f) = meta.fields.get(next) {
        let i = next;
        next += 1;
        if f.write.is_none() {
            continue;
        }
        let Some(value) = generated::get(ast, id, i) else {
            break;
        };
        if meta.write == WriteKind::Custom
            && special::out_custom_field(out, meta.tag, f.c_name, value)
        {
            continue;
        }
        out.extend_from_slice(b" :");
        out.extend_from_slice(f.c_name.as_bytes());
        out.push(b' ');
        let child = match value {
            Field::Node(n) => Item::Node(n),
            Field::List(l) => Item::List(l),
            Field::Str(s) => {
                token::out_token(out, s.map(|s| ast.strs().bytes(s)));
                continue;
            }
            Field::Bool(b) => {
                out.extend_from_slice(special::bool_text(b));
                continue;
            }
            Field::Char(c) => {
                token::out_char(out, c);
                continue;
            }
            Field::Int(v) => {
                let _ = write!(out, "{v}");
                continue;
            }
        };
        stack.push(Frame::Fields { id, meta, next });
        stack.push(Frame::Item(child));
        return;
    }
    out.push(b'}');
}

/// A `List *`: NIL is NULL in C, so `<>` (L735-L736); otherwise `_outList`.
fn start_list(out: &mut Vec<u8>, ast: &Ast, l: ListId, stack: &mut Vec<Frame>) {
    if list::len(ast, l) == 0 {
        out.extend_from_slice(b"<>");
        return;
    }
    out.push(b'(');
    stack.push(Frame::Elements { list: l, next: 0 });
}

/// Element `next` of a list, or its `)`. `_outList` writes a space after
/// every element but the last (L301-L306), which is a space before every
/// element but the first.
fn elements(out: &mut Vec<u8>, ast: &Ast, l: ListId, next: usize, stack: &mut Vec<Frame>) {
    match list::element(ast, l, next) {
        None => out.push(b')'),
        Some(element) => {
            if next > 0 {
                out.push(b' ');
            }
            stack.push(Frame::Elements {
                list: l,
                next: next + 1,
            });
            stack.push(Frame::Item(Item::Node(element)));
        }
    }
}

/// The text as a `String`. C strings may hold any bytes, and so may the
/// text; bytes that are not UTF-8 are replaced as
/// `String::from_utf8_lossy` does, which is also what pg-oracle does with
/// the oracle's text.
pub(crate) fn into_string(out: Vec<u8>) -> String {
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

#[cfg(test)]
mod tests {
    //! Expected texts are as the oracle prints them for the golden inputs
    //! named (`tests/golden/pg18/node_text.txt`), except where no SQL builds
    //! the tree; those cite outfuncs.c.

    use pg_ast::{AConst, AStar, Ast, BitString, Boolean, DefElem, Float, Integer, ListId};
    use pg_ast::{Loc, PgString, RangeVar, StrId, Value};

    use crate::{list_to_string, node_to_string};

    fn s(ast: &mut Ast, s: &str) -> StrId {
        ast.strs_mut().push(s).unwrap()
    }

    #[test]
    fn nil_null_and_null_elements() {
        let mut ast = Ast::new("");
        assert_eq!(node_to_string(&ast, None), "<>");
        assert_eq!(list_to_string(&ast, ListId::NIL), "<>");
        // `aggr_args` for `agg(*)` ("CREATE AGGREGATE agg(*) ...").
        let minus_one = ast.alloc(Integer { ival: -1 }).node();
        let l = ast.lists_mut().list_make(&[None, Some(minus_one)]);
        assert_eq!(list_to_string(&ast, l), "(<> -1)");
        // `distinct_clause` ("SELECT DISTINCT a FROM t").
        let l = ast.lists_mut().list_make(&[None]);
        assert_eq!(list_to_string(&ast, l), "(<>)");
        // A list where C has a `Node *`, in a list ("GROUPING SETS
        // ((a), ...)" holds lists in lists).
        let inner = ast.list_node(l);
        let l = ast.lists_mut().list_make(&[inner, None, inner]);
        let outer = ast.list_node(l);
        assert_eq!(node_to_string(&ast, outer), "((<>) <> (<>))");
    }

    #[test]
    fn value_nodes_and_a_const() {
        // "SELECT NULL, true, false, -1, 1.5, ..., B'101', ..., 'it''s', ''".
        let mut ast = Ast::new("");
        let values = [
            (Value::Integer(Integer { ival: -1 }), "-1"),
            (
                Value::Float(Float {
                    fval: s(&mut ast, "-2147483648"),
                }),
                "-2147483648",
            ),
            (Value::Boolean(Boolean { boolval: false }), "false"),
            (
                Value::String(PgString {
                    sval: s(&mut ast, "it's"),
                }),
                "\"it's\"",
            ),
            (
                Value::String(PgString {
                    sval: s(&mut ast, ""),
                }),
                "\"\"",
            ),
            (
                Value::String(PgString {
                    sval: s(&mut ast, "a b(c)"),
                }),
                "\"a\\ b\\(c\\)\"",
            ),
            (
                Value::BitString(BitString {
                    bsval: s(&mut ast, "b101"),
                }),
                "b101",
            ),
            (
                Value::BitString(BitString {
                    bsval: s(&mut ast, "b"),
                }),
                "b",
            ),
        ];
        for (value, text) in values {
            let c = ast.alloc(AConst {
                val: Some(value),
                location: Loc(5),
            });
            let id = match value {
                Value::Integer(x) => ast.alloc(x).node(),
                Value::Float(x) => ast.alloc(x).node(),
                Value::Boolean(x) => ast.alloc(x).node(),
                Value::String(x) => ast.alloc(x).node(),
                Value::BitString(x) => ast.alloc(x).node(),
            };
            assert_eq!(node_to_string(&ast, Some(id)), text);
            let expected = format!("{{A_CONST :val {text} :location 5}}");
            assert_eq!(node_to_string(&ast, Some(c.node())), expected);
        }
        let null = ast.alloc(AConst {
            val: None,
            location: Loc(7),
        });
        assert_eq!(
            node_to_string(&ast, Some(null.node())),
            "{A_CONST NULL :location 7}"
        );
    }

    #[test]
    fn strings_end_at_nul_as_in_c() {
        // A C string ends at its first NUL; pg-ast's strings need not.
        let mut ast = Ast::new("");
        let sval = s(&mut ast, "ab\0cd");
        let id = ast.alloc(PgString { sval }).node();
        assert_eq!(node_to_string(&ast, Some(id)), "\"ab\"");
    }

    #[test]
    fn fields_of_every_shape() {
        // "CREATE TEMP TABLE t ...": strings, a bool, a char, a node and a
        // location.
        let mut ast = Ast::new("");
        let relname = Some(s(&mut ast, "t"));
        let rv = |relpersistence| RangeVar {
            relname,
            inh: true,
            relpersistence,
            location: Loc(18),
            ..RangeVar::default()
        };
        let t = ast.alloc(rv(b't'));
        let expected = "{RANGEVAR :catalogname <> :schemaname <> :relname t :inh true \
                        :relpersistence t :alias <> :location 18}";
        assert_eq!(node_to_string(&ast, Some(t.node())), expected);
        // outChar writes NUL as `<>` (outfuncs.c L199-L204); gram.y
        // always sets relpersistence.
        let nul = ast.alloc(rv(0));
        let text = node_to_string(&ast, Some(nul.node()));
        assert!(text.contains(" :relpersistence <> "), "{text}");
        // A type without fields (`_outA_Star` is WRITE_NODE_TYPE alone).
        let star = ast.alloc(AStar {});
        assert_eq!(node_to_string(&ast, Some(star.node())), "{A_STAR}");
        // A list in a `Node *` field ("COPY ... WITH (FORMAT csv, ...)"
        // and other options hold lists in DefElem's arg).
        let x = s(&mut ast, "x");
        let x = ast.alloc(PgString { sval: x }).node();
        let l = ast.lists_mut().list_make(&[Some(x)]);
        let arg = ast.list_node(l);
        let defname = Some(s(&mut ast, "o"));
        let d = ast.alloc(DefElem {
            defname,
            arg,
            location: Loc(-1),
            ..DefElem::default()
        });
        let expected =
            "{DEFELEM :defnamespace <> :defname o :arg (\"x\") :defaction 0 :location -1}";
        assert_eq!(node_to_string(&ast, Some(d.node())), expected);
    }
}
