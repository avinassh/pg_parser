//! Every node type through the generated field access, the writer and the
//! reader, including the ten that PostgreSQL's raw trees never hold for
//! the oracle's inputs (`tests/oracle_roundtrip.rs` lists them).
//!
//! For each type built from fields, with zero values and again with every
//! field set: `make` builds it, `get` hands back each field as it was put
//! in, and the text the writer prints reads back into a tree that prints
//! the same.

use pg_ast::meta::{FieldKind, NodeMeta, WriteKind};
use pg_ast::{AConst, Ast, BitString, Boolean, Float, Integer, NODES, NodeId, NodeTag, PgString};

use crate::fields::{Field, Fields};
use crate::{generated, node_to_string, read_node};

/// The types `make` builds: those outfuncs.c writes field by field.
fn built_from_fields() -> impl Iterator<Item = &'static NodeMeta> {
    NODES.iter().filter(|m| {
        matches!(m.write, WriteKind::Generated | WriteKind::Custom) && m.tag != NodeTag::AConst
    })
}

/// A node of type `tag` for a `T *` field to point to.
fn sample(ast: &mut Ast, tag: NodeTag) -> NodeId {
    let s = ast.strs_mut().push("x").expect("room for a string");
    match tag {
        NodeTag::Integer => ast.alloc(Integer { ival: 7 }).node(),
        NodeTag::Float => ast.alloc(Float { fval: s }).node(),
        NodeTag::Boolean => ast.alloc(Boolean { boolval: true }).node(),
        NodeTag::String => ast.alloc(PgString { sval: s }).node(),
        NodeTag::BitString => ast.alloc(BitString { bsval: s }).node(),
        NodeTag::AConst => ast.alloc(AConst::default()).node(),
        NodeTag::List => {
            let l = ast.lists_mut().list_make(&[None]);
            ast.list_node(l).expect("a list that is not NIL")
        }
        _ => {
            let meta = tag.meta();
            let zeros: Vec<Field> = meta.fields.iter().map(|f| Field::zero(f.kind)).collect();
            generated::make(ast, tag, Fields(&zeros))
                .unwrap_or_else(|e| panic!("{}: {}", meta.label, e.message))
        }
    }
}

/// Field `i` of `meta` set to something other than zero.
fn set(ast: &mut Ast, meta: &NodeMeta, i: usize) -> Field {
    let f = &meta.fields[i];
    match f.kind {
        FieldKind::Node => Field::Node(Some(ast.alloc(Integer { ival: i as i32 }).node())),
        FieldKind::NodeOf(tag) => Field::Node(Some(sample(ast, tag))),
        FieldKind::List => {
            let one = ast.alloc(Integer { ival: -1 }).node();
            Field::List(ast.lists_mut().list_make(&[Some(one), None]))
        }
        // A space and a brace, which outToken escapes.
        FieldKind::Str => {
            let s = format!("{} {{{i}}}", f.c_name);
            Field::Str(Some(ast.strs_mut().push(&s).expect("room for a string")))
        }
        FieldKind::Bool => Field::Bool(true),
        FieldKind::Char => Field::Char(b'('),
        // The smallest positive value the enum has is found below.
        FieldKind::Enum(_) => Field::Int(1),
        _ => Field::Int(i as i64 + 1),
    }
}

/// `make`, moving each enum field that `make` refuses through 1..=255 and
/// then back to 0 (gen-ast gives every enum a 0, `Undefined` if C has
/// none).
fn make(ast: &mut Ast, meta: &NodeMeta, values: &mut [Field]) -> NodeId {
    loop {
        let e = match generated::make(ast, meta.tag, Fields(values)) {
            Ok(id) => return id,
            Err(e) => e,
        };
        let i = e
            .field
            .unwrap_or_else(|| panic!("{}: {}", meta.label, e.message));
        match (meta.fields[i].kind, values[i]) {
            (FieldKind::Enum(_), Field::Int(v)) if v != 0 => {
                values[i] = Field::Int(if v < 255 { v + 1 } else { 0 });
            }
            _ => panic!("{} :{}: {}", meta.label, meta.fields[i].c_name, e.message),
        }
    }
}

/// `get` gives back what `make` was given, field by field, and nothing
/// past the last field; the text reads back and prints the same.
fn check(ast: &Ast, meta: &NodeMeta, id: NodeId, values: &[Field]) -> String {
    assert_eq!(ast.tag(id), meta.tag);
    for (i, v) in values.iter().enumerate() {
        assert_eq!(
            generated::get(ast, id, i),
            Some(*v),
            "{} field {i}",
            meta.label
        );
    }
    assert_eq!(
        generated::get(ast, id, values.len()),
        None,
        "{}",
        meta.label
    );
    let text = node_to_string(ast, Some(id));
    let mut again = Ast::new("");
    let read = read_node(&mut again, &text).unwrap_or_else(|e| panic!("{text}\n{e}"));
    assert_eq!(node_to_string(&again, read), text);
    text
}

/// The node's own text: `{LABEL`, then ` :name ` for each field written
/// (`read_write_ignore` fields are not; `_outA_Expr` writes the kind as a
/// keyword, and none for `AEXPR_OP`), and `}`.
fn check_names(meta: &NodeMeta, text: &str) {
    assert!(text.starts_with(&format!("{{{}", meta.label)), "{text}");
    assert!(text.ends_with('}'), "{text}");
    for f in meta.fields {
        let shown = text.contains(&format!(" :{} ", f.c_name));
        let custom = (meta.tag, f.c_name) == (NodeTag::AExpr, "kind");
        assert_eq!(shown, f.write.is_some() && !custom, "{text}");
    }
}

#[test]
fn every_type_with_zero_fields() {
    let mut types = 0;
    for meta in built_from_fields() {
        let mut ast = Ast::new("");
        let mut values: Vec<Field> = meta.fields.iter().map(|f| Field::zero(f.kind)).collect();
        let id = make(&mut ast, meta, &mut values);
        check_names(meta, &check(&ast, meta, id, &values));
        types += 1;
    }
    assert_eq!(types, built_from_fields().count());
    assert!(types > 200, "{types}");
}

#[test]
fn every_type_with_every_field_set() {
    for meta in built_from_fields() {
        let mut ast = Ast::new("");
        let mut values: Vec<Field> = (0..meta.fields.len())
            .map(|i| set(&mut ast, meta, i))
            .collect();
        let id = make(&mut ast, meta, &mut values);
        // An ignored field (Query's queryId) reads back as 0, which
        // prints the same: it is not printed. (The children print their
        // own fields too, but none has a field named like one that its
        // parent leaves out.)
        check_names(meta, &check(&ast, meta, id, &values));
    }
}

#[test]
fn hand_written_types_are_not_built_from_fields() {
    let mut ast = Ast::new("");
    for tag in [
        NodeTag::List,
        NodeTag::AConst,
        NodeTag::Integer,
        NodeTag::Float,
        NodeTag::Boolean,
        NodeTag::String,
        NodeTag::BitString,
    ] {
        let e = generated::make(&mut ast, tag, Fields(&[])).unwrap_err();
        assert_eq!(e.field, None);
        let id = sample(&mut ast, tag);
        assert_eq!(generated::get(&ast, id, 0), None);
    }
}

#[test]
fn make_names_the_field_that_does_not_fit() {
    let mut ast = Ast::new("");
    let meta = NodeTag::RangeVar.meta();
    let mut values: Vec<Field> = meta.fields.iter().map(|f| Field::zero(f.kind)).collect();
    let alias = meta
        .fields
        .iter()
        .position(|f| f.c_name == "alias")
        .unwrap();
    values[alias] = Field::Node(Some(ast.alloc(Integer { ival: 1 }).node()));
    let e = generated::make(&mut ast, NodeTag::RangeVar, Fields(&values)).unwrap_err();
    assert_eq!(
        (e.field, e.message.as_str()),
        (Some(alias), "expected {ALIAS, found INTEGER")
    );
    values[alias] = Field::Bool(true);
    let e = generated::make(&mut ast, NodeTag::RangeVar, Fields(&values)).unwrap_err();
    assert_eq!(e.field, Some(alias));
    let e = generated::make(&mut ast, NodeTag::RangeVar, Fields(&values[..2])).unwrap_err();
    assert_eq!((e.field, e.message.as_str()), (Some(2), "missing field"));
}
