//! Clauses that statements of more than one class take: the elements of
//! an index (`index_elem`, gram.y L8271-L8346), which ON CONFLICT, CREATE
//! INDEX and EXCLUDE constraints take; reloptions (gram.y L3068-L3100),
//! which an index element's operator class and the DDL of tables and
//! indexes take; and the option lists of DDL: `definition` (L6522-L6546),
//! sequence options (L4993-L5086), foreign-data options (L5506-L5573),
//! and role names (`RoleSpec`, L17502-L17548).
//!
//! Then what the printers of DDL share: [`raw`] and [`built`], which
//! compare a node with what its rule builds, and the names of a table
//! or a type, and `IF EXISTS` and `CASCADE`, as more than one statement
//! takes them.

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::{
    Ast, DefElem, DefElemAction, DropBehavior, NodeId, NodeKind, NodeTag, RangeVar, RoleSpecType,
    SortByDir, SortByNulls, TypeName,
};

use crate::DeparseError;
use crate::expr;
use crate::machine::{Printer, R, Role, invalid};
use crate::out::{Class, Punct, is_float_text};
use crate::prec::Ex;
use crate::select::{self, PERMANENT};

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
        NodeRef::Integer(_) | NodeRef::Float(_) => numeric_only(p, node),
        _ => Err(invalid(
            Some(node.tag()),
            "a value that def_arg does not give",
        )),
    }
}

/// `NumericOnly` (gram.y L5075-L5086): an `Integer` from `SignedIconst`,
/// whose `- Iconst` reaches -2147483647 at most, or a `Float`;
/// -2147483648 is too long for an integer token, so `- FCONST` gives it
/// as a Float.
pub(crate) fn numeric_only<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    match node {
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
            "a number that is neither Integer nor Float",
        )),
    }
}

/// A `DefElem` that `makeDefElem` made: no namespace and no action.
fn plain_def_elem<'a>(
    node: NodeRef<'a>,
    what: &'static str,
) -> Result<View<'a, DefElem>, crate::DeparseError> {
    let NodeRef::DefElem(d) = node else {
        return Err(invalid(Some(node.tag()), what));
    };
    if d.defnamespace().is_some() || d.defaction() != DefElemAction::DefelemUnspec {
        return Err(invalid(
            Some(NodeTag::DefElem),
            "an option with a namespace or an action where gram.y gives neither",
        ));
    }
    Ok(d)
}

/// `def_elem` (gram.y L6529-L6537), an element of `definition`:
/// `name [= value]`.
pub(crate) fn def_elem<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let d = plain_def_elem(node, "an element of a definition that is not a DefElem")?;
    p.req_name(d.defname(), NodeTag::DefElem, Class::ColLabel)?;
    if let Some(arg) = d.arg() {
        p.op("=");
        def_arg(p, arg)?;
    }
    Ok(())
}

/// `SeqOptElem` (gram.y L5005-L5069): a sequence's option, which CREATE
/// and ALTER SEQUENCE and an identity column take. Each name has one
/// spelling; `opt_by` and `opt_with` add nothing to the tree.
pub(crate) fn seq_option<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = NodeTag::DefElem;
    let d = plain_def_elem(node, "a sequence option that is not a DefElem")?;
    let name = d
        .defname()
        .ok_or_else(|| invalid(Some(tag), "an option without a name"))?;
    match (name, d.arg()) {
        // `AS SimpleTypename`: a type name without array bounds, SETOF or
        // %TYPE, which only `Typename` takes.
        ("as", Some(NodeRef::TypeName(t))) => {
            if !t.array_bounds().is_empty() || t.setof() || t.pct_type() {
                return Err(invalid(
                    Some(NodeTag::TypeName),
                    "AS with an array, SETOF or %TYPE, which SimpleTypename does not take",
                ));
            }
            p.kw("AS");
            p.node(NodeRef::TypeName(t), Role::Type);
        }
        ("cache", Some(n)) => {
            p.kw("CACHE");
            numeric_only(p, n)?;
        }
        ("cycle", Some(NodeRef::Boolean(b))) => {
            p.kw(if b.boolval() { "CYCLE" } else { "NO CYCLE" })
        }
        ("increment", Some(n)) => {
            p.kw("INCREMENT BY");
            numeric_only(p, n)?;
        }
        ("logged", None) => p.kw("LOGGED"),
        ("maxvalue", Some(n)) => {
            p.kw("MAXVALUE");
            numeric_only(p, n)?;
        }
        ("maxvalue", None) => p.kw("NO MAXVALUE"),
        ("minvalue", Some(n)) => {
            p.kw("MINVALUE");
            numeric_only(p, n)?;
        }
        ("minvalue", None) => p.kw("NO MINVALUE"),
        ("owned_by", Some(NodeRef::List(l))) => {
            p.kw("OWNED BY");
            p.dotted(l.items(), Class::ColId, tag)?;
        }
        ("sequence_name", Some(NodeRef::List(l))) => {
            p.kw("SEQUENCE NAME");
            p.dotted(l.items(), Class::ColId, tag)?;
        }
        ("start", Some(n)) => {
            p.kw("START WITH");
            numeric_only(p, n)?;
        }
        ("restart", None) => p.kw("RESTART"),
        ("restart", Some(n)) => {
            p.kw("RESTART WITH");
            numeric_only(p, n)?;
        }
        ("unlogged", None) => p.kw("UNLOGGED"),
        _ => {
            return Err(invalid(
                Some(tag),
                "a sequence option that SeqOptElem does not give",
            ));
        }
    }
    Ok(())
}

/// `generic_option_elem`, with its name and argument (gram.y
/// L5559-L5573): an option of a foreign table, server or wrapper, `name
/// 'value'`.
pub(crate) fn generic_option<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let d = plain_def_elem(node, "a generic option that is not a DefElem")?;
    generic_option_body(p, d)
}

fn generic_option_body<'a>(p: &mut Printer<'a>, d: View<'a, DefElem>) -> R {
    let tag = NodeTag::DefElem;
    p.req_name(d.defname(), tag, Class::ColLabel)?;
    match d.arg() {
        Some(NodeRef::String(s)) => {
            p.string(s.sval());
            Ok(())
        }
        _ => Err(invalid(
            Some(tag),
            "a generic option whose value is not a String",
        )),
    }
}

/// `alter_generic_option_elem` (gram.y L5538-L5557): a generic option
/// with what ALTER does to it, `SET`, `ADD` or `DROP`, or nothing.
pub(crate) fn alter_generic_option<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = NodeTag::DefElem;
    let NodeRef::DefElem(d) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a generic option that is not a DefElem",
        ));
    };
    if d.defnamespace().is_some() {
        return Err(invalid(Some(tag), "a generic option with a namespace"));
    }
    match d.defaction() {
        DefElemAction::DefelemUnspec => generic_option_body(p, d),
        DefElemAction::DefelemSet => {
            p.kw("SET");
            generic_option_body(p, d)
        }
        DefElemAction::DefelemAdd => {
            p.kw("ADD");
            generic_option_body(p, d)
        }
        DefElemAction::DefelemDrop => {
            if d.arg().is_some() {
                return Err(invalid(Some(tag), "DROP of a generic option with a value"));
            }
            p.kw("DROP");
            p.req_name(d.defname(), tag, Class::ColLabel)
        }
    }
}

/// `RoleSpec` (gram.y L17502-L17542): a role's name, `CURRENT_ROLE`,
/// `CURRENT_USER`, `SESSION_USER`, or `public`, which is no keyword
/// but which gram.y reads as `ROLESPEC_PUBLIC` however it is written. A
/// role named `public`, or `none`, which gram.y refuses, has no text.
pub(crate) fn role_spec<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = NodeTag::RoleSpec;
    let NodeRef::RoleSpec(r) = node else {
        return Err(invalid(Some(node.tag()), "a role that is not a RoleSpec"));
    };
    let word = match r.roletype() {
        RoleSpecType::RolespecCstring => {
            let name = r
                .rolename()
                .ok_or_else(|| invalid(Some(tag), "a role without a name"))?;
            if name == "public" || name == "none" {
                return Err(invalid(Some(tag), "a role named public or none"));
            }
            return p.name(name, Class::NonReserved);
        }
        RoleSpecType::RolespecCurrentRole => "CURRENT_ROLE",
        RoleSpecType::RolespecCurrentUser => "CURRENT_USER",
        RoleSpecType::RolespecSessionUser => "SESSION_USER",
        RoleSpecType::RolespecPublic => "PUBLIC",
    };
    if r.rolename().is_some() {
        return Err(invalid(Some(tag), "a name with a role that is not one"));
    }
    p.kw(word);
    Ok(())
}

// What the printers of DDL share.

/// The node `id`'s own struct, which the printers compare with what
/// gram.y builds.
pub(crate) fn raw<T: NodeKind + Copy>(
    ast: &Ast,
    id: NodeId,
    tag: NodeTag,
) -> Result<T, DeparseError> {
    ast.try_get::<T>(id)
        .copied()
        .ok_or_else(|| invalid(Some(tag), "a node that the tree does not hold"))
}

/// `node` is what gram.y builds, or the error says what is not.
pub(crate) fn built<T: PartialEq>(node: &T, gram: &T, tag: NodeTag, what: &'static str) -> R {
    if node == gram {
        Ok(())
    } else {
        Err(invalid(Some(tag), what))
    }
}

/// A `Typename` (gram.y L14459-L14493), which takes no `%TYPE`: only
/// `func_type` does.
pub(crate) fn typename<'a>(p: &mut Printer<'a>, t: View<'a, TypeName>) -> R {
    if t.pct_type() {
        return Err(invalid(
            Some(NodeTag::TypeName),
            "%TYPE where gram.y takes a Typename",
        ));
    }
    p.node(NodeRef::TypeName(t), Role::Type);
    Ok(())
}

/// `relation_expr` (gram.y L13922-L13958) where no alias may follow:
/// `[ONLY] qualified_name`.
pub(crate) fn relation_expr<'a>(p: &mut Printer<'a>, rel: View<'a, RangeVar>) -> R {
    if rel.relpersistence() != PERMANENT || rel.alias().is_some() {
        return Err(invalid(
            Some(NodeTag::RangeVar),
            "a table name with a persistence or an alias",
        ));
    }
    if !rel.inh() {
        p.kw("ONLY");
    }
    select::qualified_name(p, rel)
}

/// A `TypeName` that `makeTypeNameFromNameList` built from `any_name`
/// (gram.y L7104-L7112; makefuncs.c L530-L540): `OF type`.
pub(crate) fn any_name_type<'a>(p: &mut Printer<'a>, t: View<'a, TypeName>) -> R {
    let tag = NodeTag::TypeName;
    let node: TypeName = raw(p.ast, t.id().node(), tag)?;
    let gram = TypeName {
        names: node.names,
        typemod: -1,
        location: node.location,
        ..Default::default()
    };
    built(&node, &gram, tag, "a type of OF with more than a name")?;
    p.dotted(t.names(), Class::ColId, tag)
}

/// `opt_drop_behavior` (gram.y L1138-L1142): RESTRICT is the default.
pub(crate) fn drop_behavior(p: &mut Printer<'_>, b: DropBehavior) {
    if b == DropBehavior::DropCascade {
        p.kw("CASCADE");
    }
}

/// `IF EXISTS`, when the command has it.
pub(crate) fn if_exists(p: &mut Printer<'_>, missing_ok: bool) {
    if missing_ok {
        p.kw("IF EXISTS");
    }
}
