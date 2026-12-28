//! MERGE (`MergeStmt`, gram.y L12573-L12742), which check's merge_with
//! class holds with WITH; select.rs prints WITH for every statement, and
//! dml.rs the table, the columns, SET, OVERRIDING and RETURNING that
//! MERGE shares with INSERT, UPDATE and DELETE.

use pg_ast::view::{NodeRef, View};
use pg_ast::{CmdType, MergeMatchKind, MergeStmt, MergeWhenClause, NodeTag, OverridingKind};

use crate::machine::{Printer, R, Role, Sep, invalid};
use crate::prec::Ex;
use crate::{dml, select};

/// `MergeStmt` (gram.y L12573-L12591): `[WITH ...] MERGE INTO table
/// [AS alias] USING table_ref ON condition`, the WHEN clauses, then
/// RETURNING.
pub(crate) fn merge_stmt<'a>(p: &mut Printer<'a>, m: View<'a, MergeStmt>) -> R {
    let tag = NodeTag::MergeStmt;
    if let Some(w) = m.with_clause() {
        select::with_clause(p, w)?;
    }
    p.kw("MERGE INTO");
    let rel = m
        .relation()
        .ok_or_else(|| invalid(Some(tag), "MERGE without a table"))?;
    dml::relation_expr_opt_alias(p, rel)?;
    p.kw("USING");
    p.req(m.source_relation(), tag, Role::From)?;
    p.kw("ON");
    p.req(m.join_condition(), tag, Role::Expr(Ex::TOP))?;
    // `merge_when_list` (L12593-L12596) has one clause at least.
    if m.merge_when_clauses().is_empty() {
        return Err(invalid(Some(tag), "MERGE without a WHEN clause"));
    }
    p.list(m.merge_when_clauses(), Sep::Nothing, Role::MergeWhen);
    dml::returning(p, m.returning_clause())
}

/// A WHEN clause (`merge_when_clause`, gram.y L12604-L12661): `WHEN
/// MATCHED`, `WHEN NOT MATCHED BY SOURCE` or `WHEN NOT MATCHED`, an
/// optional `AND condition`, then `THEN` and the action (L12663-L12742).
/// The first two take UPDATE, DELETE and DO NOTHING; the third, which
/// `BY TARGET` spells too, takes INSERT and DO NOTHING.
pub(crate) fn merge_when<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = NodeTag::MergeWhenClause;
    let NodeRef::MergeWhenClause(w) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a WHEN clause that is not a MergeWhenClause",
        ));
    };
    let matched = match w.match_kind() {
        MergeMatchKind::MergeWhenMatched => {
            p.kw("WHEN MATCHED");
            true
        }
        MergeMatchKind::MergeWhenNotMatchedBySource => {
            p.kw("WHEN NOT MATCHED BY SOURCE");
            true
        }
        MergeMatchKind::MergeWhenNotMatchedByTarget => {
            p.kw("WHEN NOT MATCHED");
            false
        }
    };
    if let Some(c) = w.condition() {
        p.kw("AND");
        p.node(c, Role::Expr(Ex::TOP));
    }
    p.kw("THEN");
    let command = w.command_type();
    if command != CmdType::CmdInsert
        && (!w.values().is_empty() || w.r#override() != OverridingKind::OverridingNotSet)
    {
        return Err(invalid(
            Some(tag),
            "VALUES or OVERRIDING in an action other than INSERT",
        ));
    }
    match command {
        CmdType::CmdUpdate if matched => {
            p.kw("UPDATE SET");
            dml::set_clause_list(p, w.target_list())
        }
        CmdType::CmdDelete if matched && w.target_list().is_empty() => {
            p.kw("DELETE");
            Ok(())
        }
        CmdType::CmdInsert if !matched => insert(p, w),
        CmdType::CmdNothing if w.target_list().is_empty() => {
            p.kw("DO NOTHING");
            Ok(())
        }
        _ => Err(invalid(
            Some(tag),
            "an action that gram.y does not build for this WHEN clause",
        )),
    }
}

/// `merge_insert` (gram.y L12689-L12735), with `merge_values_clause`
/// (L12737-L12742): `INSERT [(columns)] [OVERRIDING ...] VALUES
/// (expressions)`, or `INSERT DEFAULT VALUES`, whose list of values is
/// empty.
fn insert<'a>(p: &mut Printer<'a>, w: View<'a, MergeWhenClause>) -> R {
    p.kw("INSERT");
    if w.values().is_empty() {
        if !w.target_list().is_empty() || w.r#override() != OverridingKind::OverridingNotSet {
            return Err(invalid(
                Some(NodeTag::MergeWhenClause),
                "DEFAULT VALUES with columns or OVERRIDING",
            ));
        }
        p.kw("DEFAULT VALUES");
        return Ok(());
    }
    if !w.target_list().is_empty() {
        p.paren_list(w.target_list(), Role::InsertColumn);
    }
    dml::overriding(p, w.r#override());
    p.kw("VALUES");
    p.paren_list(w.values(), Role::Expr(Ex::TOP));
    Ok(())
}
