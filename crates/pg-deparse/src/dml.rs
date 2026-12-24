//! INSERT, UPDATE and DELETE (`InsertStmt`, `UpdateStmt` and
//! `DeleteStmt`, gram.y L12239-L12563), and what MERGE shares with them:
//! the target table and its alias, the columns of INSERT, the SET clause
//! and RETURNING.

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::{
    DeleteStmt, InferClause, InsertStmt, NodeTag, OnConflictAction, OnConflictClause,
    OverridingKind, RangeVar, ResTarget, ReturningClause, ReturningOptionKind, UpdateStmt, walk,
};

use crate::machine::{Printer, R, Role, Sel, Sep, invalid};
use crate::out::{Class, Punct};
use crate::prec::Ex;
use crate::select::{self, PERMANENT};

/// `InsertStmt` (gram.y L12239-L12249): `[WITH ...] INSERT INTO table`,
/// the columns, OVERRIDING and the query or `DEFAULT VALUES`
/// (`insert_rest`, L12269-L12302), then ON CONFLICT and RETURNING.
pub(crate) fn insert_stmt<'a>(p: &mut Printer<'a>, i: View<'a, InsertStmt>) -> R {
    let tag = NodeTag::InsertStmt;
    if let Some(w) = i.with_clause() {
        select::with_clause(p, w)?;
    }
    p.kw("INSERT INTO");
    let rel = i
        .relation()
        .ok_or_else(|| invalid(Some(tag), "INSERT without a table"))?;
    // `insert_target` (L12257-L12267): `qualified_name`, whose
    // `makeRangeVar` sets `inh` and a permanent table (makefuncs.c
    // L480-L481).
    if !rel.inh() || rel.relpersistence() != PERMANENT {
        return Err(invalid(
            Some(tag),
            "an INSERT target with ONLY or a persistence",
        ));
    }
    select::qualified_name(p, rel)?;
    alias_name(p, rel)?;
    match i.select_stmt() {
        Some(query) => {
            if !i.cols().is_empty() {
                p.paren_list(i.cols(), Role::InsertColumn);
            }
            overriding(p, i.r#override());
            p.node(query, Role::Select(Sel::Plain));
        }
        None => {
            if !i.cols().is_empty() || i.r#override() != OverridingKind::OverridingNotSet {
                return Err(invalid(
                    Some(tag),
                    "DEFAULT VALUES with columns or OVERRIDING",
                ));
            }
            p.kw("DEFAULT VALUES");
        }
    }
    if let Some(c) = i.on_conflict_clause() {
        on_conflict(p, c)?;
    }
    returning(p, i.returning_clause())
}

/// `OVERRIDING override_kind VALUE_P` (`insert_rest`, gram.y
/// L12269-L12302, and `override_kind`, L12304-L12307), which INSERT and
/// MERGE's INSERT take.
pub(crate) fn overriding(p: &mut Printer<'_>, kind: OverridingKind) {
    match kind {
        OverridingKind::OverridingNotSet => {}
        OverridingKind::OverridingUserValue => p.kw("OVERRIDING USER VALUE"),
        OverridingKind::OverridingSystemValue => p.kw("OVERRIDING SYSTEM VALUE"),
    }
}

/// `UpdateStmt` (gram.y L12497-L12513).
pub(crate) fn update_stmt<'a>(p: &mut Printer<'a>, u: View<'a, UpdateStmt>) -> R {
    let tag = NodeTag::UpdateStmt;
    if let Some(w) = u.with_clause() {
        select::with_clause(p, w)?;
    }
    p.kw("UPDATE");
    let rel = u
        .relation()
        .ok_or_else(|| invalid(Some(tag), "UPDATE without a table"))?;
    relation_expr_opt_alias(p, rel)?;
    p.kw("SET");
    set_clause_list(p, u.target_list())?;
    if !u.from_clause().is_empty() {
        p.kw("FROM");
        p.list(u.from_clause(), Sep::Comma, Role::From);
    }
    where_or_current(p, u.where_clause())?;
    returning(p, u.returning_clause())
}

/// `DeleteStmt` (gram.y L12427-L12439), with `using_clause`
/// (L12441-L12444).
pub(crate) fn delete_stmt<'a>(p: &mut Printer<'a>, d: View<'a, DeleteStmt>) -> R {
    let tag = NodeTag::DeleteStmt;
    if let Some(w) = d.with_clause() {
        select::with_clause(p, w)?;
    }
    p.kw("DELETE FROM");
    let rel = d
        .relation()
        .ok_or_else(|| invalid(Some(tag), "DELETE without a table"))?;
    relation_expr_opt_alias(p, rel)?;
    if !d.using_clause().is_empty() {
        p.kw("USING");
        p.list(d.using_clause(), Sep::Comma, Role::From);
    }
    where_or_current(p, d.where_clause())?;
    returning(p, d.returning_clause())
}

/// `relation_expr_opt_alias` (gram.y L13976-L13996), the table of
/// UPDATE, DELETE and MERGE: `relation_expr` (L13922-L13958), which is
/// `[ONLY] qualified_name`, and an alias.
pub(crate) fn relation_expr_opt_alias<'a>(p: &mut Printer<'a>, rel: View<'a, RangeVar>) -> R {
    if rel.relpersistence() != PERMANENT {
        return Err(invalid(
            Some(NodeTag::RangeVar),
            "a table with a persistence where gram.y takes relation_expr",
        ));
    }
    if !rel.inh() {
        p.kw("ONLY");
    }
    select::qualified_name(p, rel)?;
    alias_name(p, rel)
}

/// An alias without columns, `AS ColId`. `AS` keeps an alias named like
/// a keyword that may follow apart from it (`SET` in UPDATE).
fn alias_name<'a>(p: &mut Printer<'a>, rel: View<'a, RangeVar>) -> R {
    if let Some(a) = rel.alias() {
        if !a.colnames().is_empty() {
            return Err(invalid(
                Some(NodeTag::Alias),
                "an alias with columns where gram.y takes a name alone",
            ));
        }
        p.kw("AS");
        p.req_name(a.aliasname(), NodeTag::Alias, Class::ColId)?;
    }
    Ok(())
}

/// A `ResTarget`, or the error for a node that is not one.
fn res_target<'a>(
    node: NodeRef<'a>,
    what: &'static str,
) -> Result<View<'a, ResTarget>, crate::DeparseError> {
    match node {
        NodeRef::ResTarget(t) => Ok(t),
        _ => Err(invalid(Some(node.tag()), what)),
    }
}

/// `ColId opt_indirection`, the column of `insert_column_item` and
/// `set_target` (gram.y L12316-L12325, L12549-L12558). Their
/// `check_indirection` (L18932-L18946) takes `.*` only at the end.
fn column<'a>(p: &mut Printer<'a>, t: View<'a, ResTarget>) -> R {
    let tag = NodeTag::ResTarget;
    let indirection = t.indirection();
    let last = indirection.len().saturating_sub(1);
    if indirection
        .iter()
        .enumerate()
        .any(|(k, n)| k < last && matches!(n, Some(NodeRef::AStar(_))))
    {
        return Err(invalid(Some(tag), "a * before the end of an indirection"));
    }
    p.req_name(t.name(), tag, Class::ColId)?;
    p.list(indirection, Sep::Nothing, Role::Indirection);
    Ok(())
}

/// A column of INSERT (`insert_column_item`): a `ResTarget` with no
/// value.
pub(crate) fn insert_column<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let t = res_target(node, "an INSERT column that is not a ResTarget")?;
    if t.val().is_some() {
        return Err(invalid(
            Some(NodeTag::ResTarget),
            "an INSERT column with a value",
        ));
    }
    column(p, t)
}

/// The targets of SET (`set_clause_list`, gram.y L12515-L12547): `column
/// = value`, or `(a, b) = value`, which gives each of its columns a
/// `MultiAssignRef` to the one value, numbered from 1. The groups are
/// checked here, and each target prints alone ([`set_target`]).
pub(crate) fn set_clause_list<'a>(p: &mut Printer<'a>, targets: ListRef<'a>) -> R {
    let tag = NodeTag::MultiAssignRef;
    if targets.is_empty() {
        return Err(invalid(Some(NodeTag::ResTarget), "SET without a target"));
    }
    // The open group: its value, the next column's number, and how many.
    let mut group: Option<(NodeRef<'a>, i32, i32)> = None;
    for n in targets.iter() {
        let n = n.ok_or_else(|| invalid(None, "a NULL element where gram.y puts none"))?;
        let t = res_target(n, "a SET target that is not a ResTarget")?;
        let val = t
            .val()
            .ok_or_else(|| invalid(Some(NodeTag::ResTarget), "a SET target without a value"))?;
        group = match (val, group) {
            (NodeRef::MultiAssignRef(m), None) => {
                let source = m
                    .source()
                    .ok_or_else(|| invalid(Some(tag), "a MultiAssignRef without a value"))?;
                if m.colno() != 1 || m.ncolumns() < 1 {
                    return Err(invalid(
                        Some(tag),
                        "a group of SET's columns that does not start at column 1",
                    ));
                }
                (m.ncolumns() > 1).then_some((source, 2, m.ncolumns()))
            }
            (NodeRef::MultiAssignRef(m), Some((source, next, count))) => {
                // The parse gives each column the same node; a copy, as a
                // tree read back from text has, is the same value.
                let same = m.source().is_some_and(|s| {
                    s.id() == source.id()
                        || walk::equal_except_locations(p.ast, s.id(), p.ast, source.id())
                });
                if m.colno() != next || m.ncolumns() != count || !same {
                    return Err(invalid(
                        Some(tag),
                        "a group of SET's columns out of order, or with two values",
                    ));
                }
                (next < count).then_some((source, next + 1, count))
            }
            (_, Some(_)) => {
                return Err(invalid(
                    Some(tag),
                    "a group of SET's columns that ends early",
                ));
            }
            (_, None) => None,
        };
    }
    if group.is_some() {
        return Err(invalid(
            Some(tag),
            "a group of SET's columns that ends early",
        ));
    }
    p.list(targets, Sep::Comma, Role::SetTarget);
    Ok(())
}

/// A target of SET, in a list that [`set_clause_list`] has checked: the
/// first column of a group opens it, and the last closes it and prints
/// the value.
pub(crate) fn set_target<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let t = res_target(node, "a SET target that is not a ResTarget")?;
    let val = t
        .val()
        .ok_or_else(|| invalid(Some(NodeTag::ResTarget), "a SET target without a value"))?;
    match val {
        NodeRef::MultiAssignRef(m) => {
            if m.colno() == 1 {
                p.p(Punct::Open);
            }
            column(p, t)?;
            if m.colno() == m.ncolumns() {
                p.p(Punct::Close);
                p.op("=");
                p.req(m.source(), NodeTag::MultiAssignRef, Role::Expr(Ex::TOP))?;
            }
        }
        _ => {
            column(p, t)?;
            p.op("=");
            p.node(val, Role::Expr(Ex::TOP));
        }
    }
    Ok(())
}

/// `where_or_current_clause` (gram.y L14080-L14092): `WHERE expression`
/// or `WHERE CURRENT OF cursor`.
pub(crate) fn where_or_current<'a>(p: &mut Printer<'a>, w: Option<NodeRef<'a>>) -> R {
    match w {
        None => {}
        Some(NodeRef::CurrentOfExpr(c)) => {
            let tag = NodeTag::CurrentOfExpr;
            if c.cvarno() != 0 || c.cursor_param() != 0 {
                return Err(invalid(
                    Some(tag),
                    "a cursor's table or parameter, which gram.y leaves 0",
                ));
            }
            p.kw("WHERE CURRENT OF");
            p.req_name(c.cursor_name(), tag, Class::ColId)?;
        }
        Some(w) => {
            p.kw("WHERE");
            p.node(w, Role::Expr(Ex::TOP));
        }
    }
    Ok(())
}

/// `opt_on_conflict` (gram.y L12327-L12351; PostgreSQL 19 adds `DO
/// SELECT`, L12579-L12616 at REL_19_0).
fn on_conflict<'a>(p: &mut Printer<'a>, c: View<'a, OnConflictClause>) -> R {
    let tag = NodeTag::OnConflictClause;
    p.kw("ON CONFLICT");
    if let Some(i) = c.infer() {
        infer(p, i)?;
    }
    let lock = lock_strength(c);
    match c.action() {
        OnConflictAction::OnconflictNothing => {
            if !c.target_list().is_empty() || c.where_clause().is_some() || lock.is_some() {
                return Err(invalid(
                    Some(tag),
                    "DO NOTHING with SET, WHERE or a lock strength",
                ));
            }
            p.kw("DO NOTHING");
        }
        OnConflictAction::OnconflictUpdate => {
            if lock.is_some() {
                return Err(invalid(Some(tag), "DO UPDATE with a lock strength"));
            }
            p.kw("DO UPDATE SET");
            set_clause_list(p, c.target_list())?;
            where_clause(p, c.where_clause());
        }
        #[cfg(not(feature = "pg18"))]
        OnConflictAction::OnconflictSelect => {
            if !c.target_list().is_empty() {
                return Err(invalid(Some(tag), "DO SELECT with SET"));
            }
            p.kw("DO SELECT");
            if let Some(strength) = lock {
                p.kw(strength);
            }
            where_clause(p, c.where_clause());
        }
        OnConflictAction::OnconflictNone => {
            return Err(invalid(Some(tag), "ON CONFLICT without an action"));
        }
    }
    Ok(())
}

/// DO SELECT's `opt_for_locking_strength` (gram.y L13819-L13829 at
/// REL_19_0), which PostgreSQL 18 does not have.
#[cfg(feature = "pg18")]
fn lock_strength(_: View<'_, OnConflictClause>) -> Option<&'static str> {
    None
}

#[cfg(not(feature = "pg18"))]
fn lock_strength(c: View<'_, OnConflictClause>) -> Option<&'static str> {
    use pg_ast::LockClauseStrength;
    match c.lock_strength() {
        LockClauseStrength::LcsNone => None,
        LockClauseStrength::LcsForupdate => Some("FOR UPDATE"),
        LockClauseStrength::LcsFornokeyupdate => Some("FOR NO KEY UPDATE"),
        LockClauseStrength::LcsForshare => Some("FOR SHARE"),
        LockClauseStrength::LcsForkeyshare => Some("FOR KEY SHARE"),
    }
}

/// `where_clause` (gram.y L14074-L14077).
pub(crate) fn where_clause<'a>(p: &mut Printer<'a>, w: Option<NodeRef<'a>>) {
    if let Some(w) = w {
        p.kw("WHERE");
        p.node(w, Role::Expr(Ex::TOP));
    }
}

/// `opt_conf_expr` (gram.y L12353-L12375): `(index elements) [WHERE
/// ...]`, or `ON CONSTRAINT name`.
fn infer<'a>(p: &mut Printer<'a>, i: View<'a, InferClause>) -> R {
    let tag = NodeTag::InferClause;
    match i.conname() {
        Some(name) => {
            if !i.index_elems().is_empty() || i.where_clause().is_some() {
                return Err(invalid(
                    Some(tag),
                    "ON CONSTRAINT with index elements or WHERE",
                ));
            }
            p.kw("ON CONSTRAINT");
            p.name(name, Class::ColId)
        }
        None => {
            if i.index_elems().is_empty() {
                return Err(invalid(
                    Some(tag),
                    "an inference clause with neither index elements nor a constraint",
                ));
            }
            p.paren_list(i.index_elems(), Role::IndexElem);
            where_clause(p, i.where_clause());
            Ok(())
        }
    }
}

/// `returning_clause` (gram.y L12377-L12417): `RETURNING [WITH (OLD AS
/// o, NEW AS n)] targets`.
pub(crate) fn returning<'a>(p: &mut Printer<'a>, r: Option<View<'a, ReturningClause>>) -> R {
    let Some(r) = r else {
        return Ok(());
    };
    if r.exprs().is_empty() {
        return Err(invalid(
            Some(NodeTag::ReturningClause),
            "RETURNING without targets",
        ));
    }
    p.kw("RETURNING");
    if !r.options().is_empty() {
        p.kw("WITH");
        p.paren_list(r.options(), Role::ReturningOption);
    }
    p.list(r.exprs(), Sep::Comma, Role::Target);
    Ok(())
}

/// `returning_option` and `returning_option_kind` (gram.y
/// L12402-L12417): `OLD AS name` or `NEW AS name`.
pub(crate) fn returning_option<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let NodeRef::ReturningOption(o) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a RETURNING option that is not a ReturningOption",
        ));
    };
    p.kw(match o.option() {
        ReturningOptionKind::ReturningOptionOld => "OLD AS",
        ReturningOptionKind::ReturningOptionNew => "NEW AS",
    });
    p.req_name(o.value(), NodeTag::ReturningOption, Class::ColId)
}
