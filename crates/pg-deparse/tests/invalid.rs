//! Trees that no parse makes, made by hand from one that a parse does:
//! the printer refuses each as invalid (decision D101). Printed, each
//! would read back as another tree, or, where the printer writes the
//! node's text as it is, as more tokens than the node holds.

use pg_ast::walk::preorder;
use pg_ast::{AConst, Ast, BitString, Float, ListRef, NodeId, PgString, Value};
use pg_deparse::{ErrorKind, deparse};
use pg_parser::{ParseOptions, ParseOutput, RawParseMode, parse};

fn parsed(sql: &str) -> ParseOutput {
    match parse(sql, &ParseOptions::default()) {
        Ok(out) => out,
        Err(e) => panic!("{sql:?} does not parse: {e:?}"),
    }
}

/// The first node of the statements, in pre-order, that `pick` takes.
fn find(out: &ParseOutput, pick: impl Fn(&Ast, NodeId) -> bool) -> NodeId {
    let mut found = None;
    for root in ListRef::new(&out.ast, out.stmts).ids().iter().flatten() {
        preorder(&out.ast, *root, &mut |id| {
            if found.is_none() && pick(&out.ast, id) {
                found = Some(id);
            }
        });
    }
    found.expect("no node to edit")
}

/// The `String` node whose text is `text`.
fn string_node(out: &ParseOutput, text: &str) -> NodeId {
    find(out, |ast, id| {
        ast.cast::<PgString>(id)
            .is_some_and(|s| ast.strs().get(ast.get(s).sval) == text)
    })
}

/// The first `A_Const`.
fn a_const(out: &ParseOutput) -> NodeId {
    find(out, |ast, id| ast.cast::<AConst>(id).is_some())
}

fn printed(out: &ParseOutput) -> Result<String, pg_deparse::DeparseError> {
    deparse(&out.ast, out.stmts, RawParseMode::Default)
}

fn refused(out: &ParseOutput, what: &str) {
    match printed(out) {
        Err(e) => assert_eq!(e.kind, ErrorKind::Invalid, "{what}: {e}"),
        Ok(text) => panic!("{what} printed as {text:?}"),
    }
}

/// `sql` with the text of its `String` node `old` replaced by `new`.
fn with_string(sql: &str, old: &str, new: &str) -> ParseOutput {
    let mut out = parsed(sql);
    let id = string_node(&out, old);
    let text = out.ast.strs_mut().push(new).expect("room for the text");
    let s = out.ast.cast::<PgString>(id).expect("a String");
    out.ast.get_mut(s).sval = text;
    out
}

/// `sql` with the value of its first `A_Const` replaced by what `value`
/// makes of `text`.
fn with_const(sql: &str, text: &str, value: impl Fn(pg_ast::StrId) -> Value) -> ParseOutput {
    let mut out = parsed(sql);
    let id = a_const(&out);
    let text = out.ast.strs_mut().push(text).expect("room for the text");
    let c = out.ast.cast::<AConst>(id).expect("an A_Const");
    out.ast.get_mut(c).val = Some(value(text));
    out
}

#[test]
fn operator_names_must_be_one_operator() {
    for op in ["+ 1) OR (1", "!=", "=>", "=-", "@--", ""] {
        refused(&with_string("SELECT a + b", "+", op), op);
    }
    // A qualified operator's last name too.
    refused(
        &with_string(
            "SELECT a OPERATOR(s.+) b",
            "+",
            "+ b; DROP TABLE t; SELECT a +",
        ),
        "a qualified operator",
    );
    let out = with_string("SELECT a + b", "+", "@@");
    assert_eq!(printed(&out).expect("prints"), "SELECT a @@ b");
}

#[test]
fn floats_must_be_numbers_the_scanner_keeps_as_text() {
    let float = |fval| Value::Float(Float { fval });
    for f in ["1 OR 1 = 1", "5", "-5", "1e", "", "1.5; SELECT 2"] {
        refused(&with_const("SELECT 1.5", f, float), f);
    }
    let out = with_const("SELECT 1.5", "2147483648", float);
    assert_eq!(printed(&out).expect("prints"), "SELECT 2147483648");
}

#[test]
fn bit_strings_and_strings_must_read_back_whole() {
    let bits = |bsval| Value::BitString(BitString { bsval });
    refused(&with_const("SELECT B'1'", "b1' OR '1", bits), "a quote");
    refused(&with_const("SELECT B'1'", "1", bits), "no b or x");
    let string = |sval| Value::String(PgString { sval });
    refused(&with_const("SELECT 'a'", "a\0b", string), "a NUL");
    let out = with_const("SELECT 'a'", "it's", string);
    assert_eq!(printed(&out).expect("prints"), "SELECT 'it''s'");
}

#[test]
fn names_must_survive_the_scanner() {
    // The scanner cuts a name to 63 bytes.
    let long = "n".repeat(64);
    refused(&with_string("SELECT abc", "abc", &long), "64 bytes");
    refused(&with_string("SELECT abc", "abc", "a\0b"), "a NUL");
    refused(&with_string("SELECT abc", "abc", ""), "empty");
    let fits = "n".repeat(63);
    let out = with_string("SELECT abc", "abc", &fits);
    assert_eq!(printed(&out).expect("prints"), format!("SELECT {fits}"));
}
