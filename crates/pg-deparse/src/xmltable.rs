//! XMLTABLE in FROM (`xmltable`, gram.y L14135-L14301): a
//! `RangeTableFunc`, with its namespaces and its columns.

use pg_ast::view::{NodeRef, View};
use pg_ast::{NodeTag, RangeTableFunc};

use crate::machine::{Printer, R, Role, Sep, invalid};
use crate::out::{Class, Punct};
use crate::prec::Ex;
use crate::select::alias;

/// `[LATERAL] XMLTABLE([XMLNAMESPACES(namespaces),] row PASSING doc
/// COLUMNS columns) [alias]` (`table_ref`, gram.y L13642-L13656, and
/// `xmltable`, L14135-L14159). The row and the document are `c_expr`s,
/// and `PASSING`'s `BY REF` and `BY VALUE` set nothing
/// (`xmlexists_argument`, L16334-L16351).
pub(crate) fn range_table_func<'a>(p: &mut Printer<'a>, t: View<'a, RangeTableFunc>) -> R {
    let tag = NodeTag::RangeTableFunc;
    if t.columns().is_empty() {
        return Err(invalid(Some(tag), "XMLTABLE without columns"));
    }
    if t.lateral() {
        p.kw("LATERAL");
    }
    p.kw("XMLTABLE");
    p.p(Punct::Call);
    if !t.namespaces().is_empty() {
        p.kw("XMLNAMESPACES");
        p.p(Punct::Call);
        p.list(t.namespaces(), Sep::Comma, Role::XmlNamespace);
        p.p(Punct::Close);
        p.p(Punct::Comma);
    }
    p.req(t.rowexpr(), tag, Role::Expr(Ex::C))?;
    p.kw("PASSING");
    p.req(t.docexpr(), tag, Role::Expr(Ex::C))?;
    p.kw("COLUMNS");
    p.list(t.columns(), Sep::Comma, Role::XmlTableColumn);
    p.p(Punct::Close);
    if let Some(a) = t.alias() {
        alias(p, a)?;
    }
    Ok(())
}

/// A namespace of XMLNAMESPACES, a `ResTarget`: `uri AS name`, or
/// `DEFAULT uri` without a name (`xml_namespace_el`, gram.y
/// L14284-L14301).
pub(crate) fn namespace<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = NodeTag::ResTarget;
    let NodeRef::ResTarget(t) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a namespace that is not a ResTarget",
        ));
    };
    if !t.indirection().is_empty() {
        return Err(invalid(Some(tag), "a namespace with an indirection"));
    }
    let uri = t
        .val()
        .ok_or_else(|| invalid(Some(tag), "a namespace without a URI"))?;
    match t.name() {
        Some(name) => {
            p.node(uri, Role::Expr(Ex::B));
            p.kw("AS");
            p.name(name, Class::ColLabel)
        }
        None => {
            p.kw("DEFAULT");
            p.node(uri, Role::Expr(Ex::B));
            Ok(())
        }
    }
}

/// A column of XMLTABLE, a `RangeTableFuncCol` (`xmltable_column_el`,
/// gram.y L14165-L14248): `name FOR ORDINALITY`, or `name type` and its
/// options. The options are `b_expr`s and keywords in any order, each
/// at most once, which gives one tree for every order: this prints
/// `PATH`, `DEFAULT`, then `NOT NULL`, and leaves out `NULL`, which
/// sets what no option does (`xmltable_column_option_el`,
/// L14257-L14275). An `IDENT` option named `path` or `default` is the
/// keyword's option.
pub(crate) fn column<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = NodeTag::RangeTableFuncCol;
    let NodeRef::RangeTableFuncCol(c) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a column of XMLTABLE that is not a RangeTableFuncCol",
        ));
    };
    p.req_name(c.colname(), tag, Class::ColId)?;
    if c.for_ordinality() {
        if c.type_name().is_some()
            || c.colexpr().is_some()
            || c.coldefexpr().is_some()
            || c.is_not_null()
        {
            return Err(invalid(
                Some(tag),
                "FOR ORDINALITY with a type, a path, a default or NOT NULL",
            ));
        }
        p.kw("FOR ORDINALITY");
        return Ok(());
    }
    let ty = c
        .type_name()
        .ok_or_else(|| invalid(Some(tag), "a column without a type"))?;
    p.node(NodeRef::TypeName(ty), Role::Type);
    if let Some(path) = c.colexpr() {
        p.kw("PATH");
        p.node(path, Role::Expr(Ex::B));
    }
    if let Some(default) = c.coldefexpr() {
        p.kw("DEFAULT");
        p.node(default, Role::Expr(Ex::B));
    }
    if c.is_not_null() {
        p.kw("NOT NULL");
    }
    Ok(())
}
