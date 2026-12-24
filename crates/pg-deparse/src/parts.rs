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
//! takes them; and the SET and RESET of a setting that a function, a
//! role or a database keeps (from `set_rest` to
//! `FunctionSetResetClause`, gram.y L1630-L1963).

use pg_ast::view::{ListRef, NodeRef, View, a_const::Val};
use pg_ast::{
    Ast, DefElem, DefElemAction, DropBehavior, NodeId, NodeKind, NodeTag, RangeVar, RoleSpecType,
    SortByDir, SortByNulls, TypeName, VariableSetKind as Kind, VariableSetStmt,
};
use pg_lexer::NAMEDATALEN;

use crate::DeparseError;
use crate::expr;
use crate::machine::{Printer, R, Role, Sep, invalid};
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
pub(crate) fn plain_def_elem<'a>(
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

/// `definition` (gram.y L6522-L6537): `(name [= value], ...)`, with one
/// element at least.
pub(crate) fn definition<'a>(p: &mut Printer<'a>, list: ListRef<'a>, tag: NodeTag) -> R {
    if list.is_empty() {
        return Err(invalid(Some(tag), "an empty definition"));
    }
    p.paren_list(list, Role::DefElem);
    Ok(())
}

/// `opt_definition` (gram.y L8884-L8887): `WITH (name [= value], ...)`,
/// or nothing when the list is empty.
pub(crate) fn opt_definition<'a>(p: &mut Printer<'a>, list: ListRef<'a>) {
    if !list.is_empty() {
        p.kw("WITH");
        p.paren_list(list, Role::DefElem);
    }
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

/// `create_generic_options` (gram.y L5506-L5509): `OPTIONS (name
/// 'value', ...)`, or nothing for none.
pub(crate) fn generic_options<'a>(p: &mut Printer<'a>, options: ListRef<'a>) {
    if !options.is_empty() {
        p.kw("OPTIONS");
        p.paren_list(options, Role::GenericOption);
    }
}

/// `alter_generic_options` (gram.y L5523-L5525): `OPTIONS (...)`.
pub(crate) fn alter_generic_options<'a>(p: &mut Printer<'a>, list: ListRef<'a>) {
    p.kw("OPTIONS");
    p.paren_list(list, Role::AlterGenericOption);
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

/// `utility_option_list` (gram.y L11963-L11972) in parentheses: the
/// options of VACUUM, ANALYZE, CLUSTER, REINDEX and EXPLAIN, and in
/// PostgreSQL 19 of REPACK, CHECKPOINT and WAIT too. It holds one
/// option at least.
pub(crate) fn utility_option_list<'a>(p: &mut Printer<'a>, list: ListRef<'a>, tag: NodeTag) -> R {
    if list.is_empty() {
        return Err(invalid(Some(tag), "an empty list of options"));
    }
    p.paren_list(list, Role::UtilityOption);
    Ok(())
}

/// `utility_option_elem`, with `utility_option_name` and
/// `utility_option_arg` (gram.y L11979-L11996): `name [value]`.
///
/// The name is a `NonReservedWord`, or `analyze` from `ANALYZE` or
/// `ANALYSE`, which are reserved (`analyze_keyword`, L11974-L11977),
/// or `format` from `FORMAT_LA`, which an unreserved `FORMAT` gives as
/// well. The value is a number (`NumericOnly`, L5075-L5086), nothing,
/// or a `String` (`opt_boolean_or_string`, L1828-L1838), which `TRUE`,
/// `FALSE`, `ON`, a word and a string all give, so it prints as a
/// string.
pub(crate) fn utility_option<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let d = plain_def_elem(node, "a utility statement's option that is not a DefElem")?;
    match d.defname() {
        Some("analyze") => p.kw("ANALYZE"),
        name => p.req_name(name, NodeTag::DefElem, Class::NonReserved)?,
    }
    match d.arg() {
        None => {}
        Some(NodeRef::String(value)) => p.string(value.sval()),
        Some(number @ (NodeRef::Integer(_) | NodeRef::Float(_))) => numeric_only(p, number)?,
        Some(other) => {
            return Err(invalid(
                Some(other.tag()),
                "an option's value that utility_option_arg does not give",
            ));
        }
    }
    Ok(())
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

/// `role_list` (gram.y L17544-L17548): one `RoleSpec` or more.
pub(crate) fn role_list<'a>(p: &mut Printer<'a>, roles: ListRef<'a>, tag: NodeTag) -> R {
    if roles.is_empty() {
        return Err(invalid(Some(tag), "a list of roles that is empty"));
    }
    p.list(roles, Sep::Comma, Role::RoleSpec);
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

/// `'(' type_list ')'` (`type_list`, gram.y L16745-L16747): `Typename`s,
/// one at least.
pub(crate) fn type_list<'a>(p: &mut Printer<'a>, list: ListRef<'a>, tag: NodeTag) -> R {
    if list.is_empty() {
        return Err(invalid(Some(tag), "an empty list of types"));
    }
    p.p(Punct::Open);
    for (i, t) in list.iter().enumerate() {
        if i > 0 {
            p.p(Punct::Comma);
        }
        let Some(NodeRef::TypeName(t)) = t else {
            return Err(invalid(Some(tag), "a list of types that holds no type"));
        };
        typename(p, t)?;
    }
    p.p(Punct::Close);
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

// SET and RESET.

/// `var_name` (gram.y L1807-L1810): `ColId`s that `psprintf` joins with
/// dots into one string. A quoted name may hold dots too, as in
/// `"a."."b"`, whose string is `a..b`, so the printer chooses where the
/// names end: at the first dot from which the rest can still be cut into
/// names that are not empty and that the scanner keeps whole, of
/// `NAMEDATALEN - 1` bytes at most. `a.b` prints as it reads, and `a..b`
/// as `a.".b"`, which joins back into the same string.
pub(crate) fn var_name<'a>(p: &mut Printer<'a>, name: &'a str, tag: NodeTag) -> R {
    let bytes = name.as_bytes();
    let n = bytes.len();
    // `len[i]`: the length of the first name in the cut of `name[i..]`,
    // or 0 if it has none, found from the end.
    let mut len = vec![0u8; n + 1];
    for i in (0..n).rev() {
        let found = (1..=(n - i).min(NAMEDATALEN - 1)).find(|&k| {
            let end = i + k;
            end == n || (bytes.get(end) == Some(&b'.') && len.get(end + 1).is_some_and(|&l| l > 0))
        });
        if let (Some(k), Some(slot)) = (found, len.get_mut(i)) {
            *slot = u8::try_from(k).unwrap_or(0);
        }
    }
    let mut i = 0;
    while i <= n {
        let k = len.get(i).map_or(0, |&k| usize::from(k));
        let part = name.get(i..i + k).filter(|_| k > 0).ok_or_else(|| {
            invalid(
                Some(tag),
                "a setting's name that no names joined with dots give",
            )
        })?;
        if i > 0 {
            p.p(Punct::Dot);
        }
        p.name(part, Class::ColId)?;
        i += k + 1;
    }
    Ok(())
}

/// A signed number of `NumericOnly` (gram.y L5075-L5086) that
/// `makeAConst` made an `A_Const` (L18854-L18876).
fn signed_const<'a>(p: &mut Printer<'a>, val: Option<Val<'a>>, tag: NodeTag) -> R {
    match val {
        Some(Val::Ival(i)) => {
            if i == i32::MIN {
                return Err(invalid(Some(tag), "-2147483648 as an Integer"));
            }
            p.int(i64::from(i));
        }
        Some(Val::Fval(f)) => {
            if !is_float_text(f) {
                return Err(invalid(
                    Some(tag),
                    "a Float whose text is no number that the scanner keeps as text",
                ));
            }
            p.num(f);
        }
        _ => return Err(invalid(Some(tag), "a value that is not a number")),
    }
    Ok(())
}

/// `var_value` (gram.y L1816-L1820): a string, for which every
/// `opt_boolean_or_string` makes a string constant (`TRUE` the string
/// `true`), or a signed number.
fn var_value<'a>(p: &mut Printer<'a>, node: Option<NodeRef<'a>>) -> R {
    let tag = NodeTag::AConst;
    let Some(NodeRef::AConst(c)) = node else {
        return Err(invalid(
            Some(tag),
            "a setting's value that is not a constant",
        ));
    };
    match c.val() {
        Some(Val::Sval(s)) => {
            p.string(s);
            Ok(())
        }
        val => signed_const(p, val, tag),
    }
}

/// `zone_value` (gram.y L1848-L1885) that is not NULL: a string, a
/// signed number, or an interval: `INTERVAL 'text'` with `HOUR`,
/// `MINUTE` or `HOUR TO MINUTE`, the only `opt_interval`s that the rule
/// keeps, or `INTERVAL(p) 'text'`, whose typmods are the full range
/// (`INTERVAL_FULL_RANGE`, timestamp.h L76) and `p`.
fn zone_value<'a>(p: &mut Printer<'a>, node: Option<NodeRef<'a>>) -> R {
    let tag = NodeTag::TypeCast;
    let bad = || invalid(Some(tag), "a time zone that zone_value does not give");
    let c = match node {
        Some(NodeRef::AConst(_)) => return var_value(p, node),
        Some(NodeRef::TypeCast(c)) => c,
        _ => return Err(bad()),
    };
    let (Some(NodeRef::AConst(arg)), Some(t)) = (c.arg(), c.type_name()) else {
        return Err(bad());
    };
    let Some(Val::Sval(text)) = arg.val() else {
        return Err(bad());
    };
    // `ConstInterval` (L14824-L14830): `SystemTypeName("interval")`.
    let names: Vec<_> = t.names().iter().collect();
    let interval = matches!(
        names.as_slice(),
        [Some(NodeRef::String(a)), Some(NodeRef::String(b))]
            if a.sval() == "pg_catalog" && b.sval() == "interval"
    );
    if !interval
        || t.type_oid() != 0
        || t.setof()
        || t.pct_type()
        || t.typemod() != -1
        || !t.array_bounds().is_empty()
    {
        return Err(bad());
    }
    let int = |n: Option<NodeRef<'a>>| match n {
        Some(NodeRef::AConst(c)) => match c.val() {
            Some(Val::Ival(i)) => Some(i),
            _ => None,
        },
        _ => None,
    };
    // `INTERVAL_MASK(b)` is `1 << b` (timestamp.h L73), and `HOUR` and
    // `MINUTE` are 10 and 11 (datetime.h L100-L101).
    const HOUR: i32 = 1 << 10;
    const MINUTE: i32 = 1 << 11;
    const FULL_RANGE: i32 = 0x7FFF;
    let typmods = t.typmods();
    let fields = match (typmods.len(), int(typmods.first().flatten())) {
        (0, _) => None,
        (1, Some(HOUR)) => Some("HOUR"),
        (1, Some(MINUTE)) => Some("MINUTE"),
        (1, Some(m)) if m == HOUR | MINUTE => Some("HOUR TO MINUTE"),
        (2, Some(FULL_RANGE)) => {
            let precision = typmods
                .get(1)
                .and_then(int)
                .filter(|&n| n >= 0)
                .ok_or_else(bad)?;
            p.kw("INTERVAL");
            p.p(Punct::Call);
            p.int(i64::from(precision));
            p.p(Punct::Close);
            p.string(text);
            return Ok(());
        }
        _ => return Err(bad()),
    };
    p.kw("INTERVAL");
    p.string(text);
    if let Some(fields) = fields {
        p.kw(fields);
    }
    Ok(())
}

/// The one value of a `VariableSetStmt` that a special form takes.
fn one_arg<'a>(v: View<'a, VariableSetStmt>) -> Option<NodeRef<'a>> {
    match v.args().len() {
        1 => v.args().first().flatten(),
        _ => None,
    }
}

/// Whether the one value is PostgreSQL 19's NULL (`var_name TO NULL_P`
/// and `var_name '=' NULL_P`, gram.y L1727-L1746 at REL_19_0), which
/// `makeNullAConst` makes and no `var_list` holds.
#[cfg(not(feature = "pg18"))]
fn null_value(v: View<'_, VariableSetStmt>) -> bool {
    matches!(one_arg(v), Some(NodeRef::AConst(c)) if c.val().is_none())
}

/// PostgreSQL 18's SET has no NULL.
#[cfg(feature = "pg18")]
fn null_value(_: View<'_, VariableSetStmt>) -> bool {
    false
}

/// `set_rest_more` (gram.y L1697-L1805). Of the forms that build the
/// tree of a generic one, `SCHEMA 'x'` that of `search_path TO 'x'`,
/// `NAMES` `client_encoding`'s, `ROLE` `role`'s and `SESSION
/// AUTHORIZATION` `session_authorization`'s, the generic one prints;
/// `TIME ZONE` and `XML OPTION` set `jumble_args`, which tells theirs
/// from `timezone TO ...` and `xmloption TO ...`.
fn set_rest_more<'a>(p: &mut Printer<'a>, v: View<'a, VariableSetStmt>) -> R {
    let tag = NodeTag::VariableSetStmt;
    let bad = || invalid(Some(tag), "a SET that set_rest_more does not give");
    let name = v.name().ok_or_else(bad)?;
    let args = v.args();
    match (v.kind(), v.jumble_args()) {
        (Kind::VarSetValue, true) if name == "timezone" => {
            let zone = one_arg(v).ok_or_else(bad)?;
            p.kw("TIME ZONE");
            zone_value(p, Some(zone))
        }
        (Kind::VarSetDefault, true) if name == "timezone" && args.is_empty() => {
            p.kw("TIME ZONE DEFAULT");
            Ok(())
        }
        (Kind::VarSetValue, true) if name == "xmloption" => {
            let Some(NodeRef::AConst(c)) = one_arg(v) else {
                return Err(bad());
            };
            let option = match c.val() {
                Some(Val::Sval("DOCUMENT")) => "DOCUMENT",
                Some(Val::Sval("CONTENT")) => "CONTENT",
                _ => return Err(bad()),
            };
            p.kw("XML OPTION");
            p.kw(option);
            Ok(())
        }
        (Kind::VarSetValue, false) if !args.is_empty() => {
            var_name(p, name, tag)?;
            p.kw("TO");
            if null_value(v) {
                p.kw("NULL");
                return Ok(());
            }
            for (i, arg) in args.iter().enumerate() {
                if i > 0 {
                    p.p(Punct::Comma);
                }
                var_value(p, arg)?;
            }
            Ok(())
        }
        (Kind::VarSetDefault, false) if args.is_empty() => {
            var_name(p, name, tag)?;
            p.kw("TO DEFAULT");
            Ok(())
        }
        (Kind::VarSetCurrent, false) if args.is_empty() => {
            var_name(p, name, tag)?;
            p.kw("FROM CURRENT");
            Ok(())
        }
        (Kind::VarSetMulti, false) if name == "TRANSACTION SNAPSHOT" => {
            let Some(NodeRef::AConst(c)) = one_arg(v) else {
                return Err(bad());
            };
            let Some(Val::Sval(snapshot)) = c.val() else {
                return Err(bad());
            };
            p.kw("TRANSACTION SNAPSHOT");
            p.string(snapshot);
            Ok(())
        }
        _ => Err(bad()),
    }
}

/// `reset_rest` and `generic_reset` (gram.y L1902-L1951): a setting's
/// name, or `ALL`. `TIME ZONE`, `TRANSACTION ISOLATION LEVEL` and
/// `SESSION AUTHORIZATION` build the trees of `timezone`,
/// `transaction_isolation` and `session_authorization`.
pub(crate) fn reset_rest<'a>(p: &mut Printer<'a>, v: View<'a, VariableSetStmt>) -> R {
    let tag = NodeTag::VariableSetStmt;
    if !v.args().is_empty() || v.jumble_args() {
        return Err(invalid(Some(tag), "a RESET with values"));
    }
    match (v.kind(), v.name()) {
        (Kind::VarReset, Some(name)) => var_name(p, name, tag),
        (Kind::VarResetAll, None) => {
            p.kw("ALL");
            Ok(())
        }
        _ => Err(invalid(Some(tag), "a RESET that reset_rest does not give")),
    }
}

/// `FunctionSetResetClause` (gram.y L1960-L1963): `SET set_rest_more`
/// or `RESET reset_rest`, which no `SET LOCAL` makes.
pub(crate) fn function_set_reset<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    set_or_reset(p, node, set_rest_more)
}

/// `SetResetClause` (gram.y L1954-L1957), which ALTER ROLE and ALTER
/// DATABASE take: `SET set_rest` or `RESET reset_rest`, which no `SET
/// LOCAL` makes either.
pub(crate) fn set_reset_clause<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    set_or_reset(p, node, set_rest)
}

/// `SET` and what `set` prints, or `RESET reset_rest`.
fn set_or_reset<'a>(
    p: &mut Printer<'a>,
    node: NodeRef<'a>,
    set: fn(&mut Printer<'a>, View<'a, VariableSetStmt>) -> R,
) -> R {
    let tag = NodeTag::VariableSetStmt;
    let NodeRef::VariableSetStmt(v) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a SET or RESET that is not a VariableSetStmt",
        ));
    };
    if v.is_local() {
        return Err(invalid(Some(tag), "SET LOCAL where gram.y takes SET"));
    }
    if matches!(v.kind(), Kind::VarReset | Kind::VarResetAll) {
        p.kw("RESET");
        reset_rest(p, v)
    } else {
        p.kw("SET");
        set(p, v)
    }
}

/// `set_rest` (gram.y L1630-L1654): `set_rest_more`, or `TRANSACTION`
/// or `SESSION CHARACTERISTICS AS TRANSACTION` and a list of
/// transaction modes, which set `jumble_args`.
pub(crate) fn set_rest<'a>(p: &mut Printer<'a>, v: View<'a, VariableSetStmt>) -> R {
    if v.kind() != Kind::VarSetMulti || !v.jumble_args() {
        return set_rest_more(p, v);
    }
    let words = match v.name() {
        Some("TRANSACTION") => "TRANSACTION",
        Some("SESSION CHARACTERISTICS") => "SESSION CHARACTERISTICS AS TRANSACTION",
        _ => {
            return Err(invalid(
                Some(NodeTag::VariableSetStmt),
                "a SET that set_rest does not give",
            ));
        }
    };
    p.kw(words);
    transaction_modes(p, v.args(), NodeTag::VariableSetStmt)
}

/// `generic_set` (gram.y L1656-L1695), which ALTER SYSTEM takes: a
/// setting's name and its values, or `DEFAULT`, as `set_rest_more`
/// prints them, but none of its other forms.
pub(crate) fn generic_set<'a>(p: &mut Printer<'a>, v: View<'a, VariableSetStmt>) -> R {
    if v.jumble_args() || !matches!(v.kind(), Kind::VarSetValue | Kind::VarSetDefault) {
        return Err(invalid(
            Some(NodeTag::VariableSetStmt),
            "a SET that generic_set does not give",
        ));
    }
    set_rest_more(p, v)
}

/// `transaction_mode_list` (gram.y L11256-L11263): one
/// `transaction_mode_item` (L11237-L11253) or more, with commas between
/// them, which the list may leave out. `tag` names the statement that
/// holds the list.
pub(crate) fn transaction_modes<'a>(p: &mut Printer<'a>, modes: ListRef<'a>, tag: NodeTag) -> R {
    if modes.is_empty() {
        return Err(invalid(
            Some(tag),
            "a list of transaction modes that is empty",
        ));
    }
    for (i, mode) in modes.iter().enumerate() {
        if i > 0 {
            p.p(Punct::Comma);
        }
        let mode = mode.ok_or_else(|| invalid(Some(tag), "a transaction mode that is NULL"))?;
        let d = plain_def_elem(mode, "a transaction mode that is not a DefElem")?;
        let value = match d.arg() {
            Some(NodeRef::AConst(c)) => c.val(),
            _ => None,
        };
        let words = match (d.defname(), value) {
            (Some("transaction_isolation"), Some(Val::Sval("read uncommitted"))) => {
                "ISOLATION LEVEL READ UNCOMMITTED"
            }
            (Some("transaction_isolation"), Some(Val::Sval("read committed"))) => {
                "ISOLATION LEVEL READ COMMITTED"
            }
            (Some("transaction_isolation"), Some(Val::Sval("repeatable read"))) => {
                "ISOLATION LEVEL REPEATABLE READ"
            }
            (Some("transaction_isolation"), Some(Val::Sval("serializable"))) => {
                "ISOLATION LEVEL SERIALIZABLE"
            }
            (Some("transaction_read_only"), Some(Val::Ival(1))) => "READ ONLY",
            (Some("transaction_read_only"), Some(Val::Ival(0))) => "READ WRITE",
            (Some("transaction_deferrable"), Some(Val::Ival(1))) => "DEFERRABLE",
            (Some("transaction_deferrable"), Some(Val::Ival(0))) => "NOT DEFERRABLE",
            _ => {
                return Err(invalid(
                    Some(NodeTag::DefElem),
                    "a transaction mode that transaction_mode_item does not give",
                ));
            }
        };
        p.kw(words);
    }
    Ok(())
}
