//! Clauses that statements of more than one class take: the elements of
//! an index (`index_elem`, gram.y L8271-L8346), which ON CONFLICT, CREATE
//! INDEX and EXCLUDE constraints take, and reloptions (gram.y
//! L3068-L3100), which an index element's operator class and the DDL of
//! tables and indexes take.

use pg_ast::view::{ListRef, NodeRef};
use pg_ast::{DefElemAction, NodeTag, SortByDir, SortByNulls};

use crate::expr;
use crate::machine::{Printer, R, Role, invalid};
use crate::out::{Class, Punct, is_float_text};
use crate::prec::Ex;

/// An element of an index (`index_elem`, gram.y L8308-L8323, with
/// `index_elem_options`, L8276-L8301): a column, or an expression in
/// parentheses, then its collation, operator class, order and order of
/// nulls.
pub(crate) fn index_elem<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = NodeTag::IndexElem;
    let NodeRef::IndexElem(e) = node else {
        return Err(invalid(
            Some(node.tag()),
            "an index element that is not an IndexElem",
        ));
    };
    if e.indexcolname().is_some() {
        return Err(invalid(
            Some(tag),
            "an index column's name, which index_elem does not set",
        ));
    }
    match (e.name(), e.expr()) {
        (Some(name), None) => p.name(name, Class::ColId)?,
        // `'(' a_expr ')'` takes every expression, and the bare
        // `func_expr_windowless` gives none that it does not.
        (None, Some(x)) => {
            p.p(Punct::Open);
            p.node(x, Role::Expr(Ex::TOP));
            p.p(Punct::Close);
        }
        _ => {
            return Err(invalid(
                Some(tag),
                "an index element with both or neither of a column and an expression",
            ));
        }
    }
    if !e.collation().is_empty() {
        p.kw("COLLATE");
        p.dotted(e.collation(), Class::ColId, tag)?;
    }
    if !e.opclass().is_empty() {
        p.dotted(e.opclass(), Class::ColId, tag)?;
        if !e.opclassopts().is_empty() {
            reloptions(p, e.opclassopts());
        }
    } else if !e.opclassopts().is_empty() {
        return Err(invalid(
            Some(tag),
            "an operator class's options without the class",
        ));
    }
    match e.ordering() {
        SortByDir::SortbyDefault => {}
        SortByDir::SortbyAsc => p.kw("ASC"),
        SortByDir::SortbyDesc => p.kw("DESC"),
        SortByDir::SortbyUsing => {
            return Err(invalid(
                Some(tag),
                "USING, which an index element does not take",
            ));
        }
    }
    match e.nulls_ordering() {
        SortByNulls::SortbyNullsDefault => {}
        SortByNulls::SortbyNullsFirst => p.kw("NULLS FIRST"),
        SortByNulls::SortbyNullsLast => p.kw("NULLS LAST"),
    }
    Ok(())
}

/// `reloptions` (gram.y L3068-L3070): `(name = value, ...)`, which has
/// at least one.
pub(crate) fn reloptions<'a>(p: &mut Printer<'a>, options: ListRef<'a>) {
    p.paren_list(options, Role::RelOption);
}

/// `reloption_elem` (gram.y L3082-L3100): `[namespace.]name [= value]`,
/// a `DefElem` that `makeDefElem` or `makeDefElemExtended` makes with no
/// action.
pub(crate) fn reloption<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = NodeTag::DefElem;
    let NodeRef::DefElem(d) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a reloption that is not a DefElem",
        ));
    };
    if d.defaction() != DefElemAction::DefelemUnspec {
        return Err(invalid(Some(tag), "a reloption with an action"));
    }
    if let Some(namespace) = d.defnamespace() {
        p.name(namespace, Class::ColLabel)?;
        p.p(Punct::Dot);
    }
    p.req_name(d.defname(), tag, Class::ColLabel)?;
    if let Some(arg) = d.arg() {
        p.op("=");
        def_arg(p, arg)?;
    }
    Ok(())
}

/// `def_arg` (gram.y L6540-L6546). A reserved keyword and `NONE` give
/// the `String` that a string constant of the same text gives, so a
/// `String` prints as a string constant, and an operator, which
/// `qual_all_Op` makes a list, as `OPERATOR(...)`.
pub(crate) fn def_arg<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    match node {
        // `func_type`.
        NodeRef::TypeName(_) => {
            p.node(node, Role::Type);
            Ok(())
        }
        NodeRef::String(s) => {
            p.string(s.sval());
            Ok(())
        }
        NodeRef::List(l) => expr::operator(p, l.items(), NodeTag::List),
        // `NumericOnly` (gram.y L5075-L5086): `SignedIconst`, whose
        // `- Iconst` reaches -2147483647 at most; -2147483648 is too long
        // for an integer token, so `- FCONST` gives it as a Float.
        NodeRef::Integer(i) => {
            if i.ival() == i32::MIN {
                return Err(invalid(Some(NodeTag::Integer), "-2147483648 as an Integer"));
            }
            p.int(i64::from(i.ival()));
            Ok(())
        }
        NodeRef::Float(f) => {
            if !is_float_text(f.fval()) {
                return Err(invalid(
                    Some(NodeTag::Float),
                    "a Float whose text is no number that the scanner keeps as text",
                ));
            }
            p.num(f.fval());
            Ok(())
        }
        _ => Err(invalid(
            Some(node.tag()),
            "a value that def_arg does not give",
        )),
    }
}
