//! Maintenance and the other statements on a database's data: VACUUM and
//! ANALYZE, CLUSTER (PostgreSQL 19's CLUSTER and REPACK), REINDEX, LOCK,
//! TRUNCATE, REFRESH MATERIALIZED VIEW, CHECKPOINT, LOAD, DROP OWNED and
//! REASSIGN OWNED, and PostgreSQL 19's WAIT FOR LSN.
//!
//! Where a statement takes its options both as words and in parentheses,
//! the words give the options that the same words in parentheses give,
//! so the options print in parentheses.

#[cfg(feature = "pg18")]
use pg_ast::ClusterStmt;
use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::{
    CheckPointStmt, DropOwnedStmt, LoadStmt, LockStmt, NodeTag, ReassignOwnedStmt,
    RefreshMatViewStmt, ReindexObjectType, ReindexStmt, TruncateStmt, VacuumStmt,
};
#[cfg(not(feature = "pg18"))]
use pg_ast::{RepackCommand, RepackStmt, WaitStmt};
use pg_parser::actions::support::{
    AccessExclusiveLock, AccessShareLock, ExclusiveLock, RowExclusiveLock, RowShareLock, ShareLock,
    ShareRowExclusiveLock, ShareUpdateExclusiveLock,
};

use crate::machine::{Printer, R, invalid};
use crate::out::{Class, Punct};
use crate::parts::{drop_behavior, relation_expr, role_list, role_spec, utility_option_list};
use crate::select;

/// `VACUUM` or `ANALYZE` (gram.y L11908-L11961):
///
/// ```text
/// VACUUM [(option, ...)] [table [(column, ...)], ...]
/// ANALYZE [(option, ...)] [table [(column, ...)], ...]
/// ```
///
/// VACUUM's words before the tables, `FULL`, `FREEZE`, `VERBOSE` and
/// `ANALYZE`, give their options in that order, and ANALYZE's `VERBOSE`
/// gives its one. PostgreSQL 19 keeps both (L12193-L12243 at REL_19_0).
pub(crate) fn vacuum_stmt<'a>(p: &mut Printer<'a>, s: View<'a, VacuumStmt>) -> R {
    let tag = NodeTag::VacuumStmt;
    p.kw(if s.is_vacuumcmd() {
        "VACUUM"
    } else {
        "ANALYZE"
    });
    if !s.options().is_empty() {
        utility_option_list(p, s.options(), tag)?;
    }
    for (i, node) in s.rels().iter().enumerate() {
        if i > 0 {
            p.p(Punct::Comma);
        }
        let Some(NodeRef::VacuumRelation(v)) = node else {
            return Err(invalid(
                Some(tag),
                "a table of VACUUM or ANALYZE that is not a VacuumRelation",
            ));
        };
        // `vacuum_relation` (L12021-L12026): `makeVacuumRelation` gives
        // the table no OID.
        if v.oid() != 0 {
            return Err(invalid(
                Some(NodeTag::VacuumRelation),
                "a table with an OID, which gram.y never gives",
            ));
        }
        let rel = v.relation().ok_or_else(|| {
            invalid(
                Some(NodeTag::VacuumRelation),
                "a VacuumRelation without a table",
            )
        })?;
        relation_expr(p, rel)?;
        columns(p, v.va_cols());
    }
    Ok(())
}

/// `opt_name_list` (gram.y L12016-L12019): the columns in parentheses,
/// or nothing for none.
fn columns<'a>(p: &mut Printer<'a>, cols: ListRef<'a>) {
    if !cols.is_empty() {
        p.name_list(cols, Class::ColId);
    }
}

/// PostgreSQL 18's `CLUSTER` (gram.y L11837-L11897):
///
/// ```text
/// CLUSTER [(option, ...)] [table [USING index]]
/// ```
///
/// `VERBOSE` before the table gives the option that `(VERBOSE)` gives,
/// and `CLUSTER index ON table`, the form before 8.3, the tree of
/// `CLUSTER table USING index`.
#[cfg(feature = "pg18")]
pub(crate) fn cluster_stmt<'a>(p: &mut Printer<'a>, s: View<'a, ClusterStmt>) -> R {
    let tag = NodeTag::ClusterStmt;
    p.kw("CLUSTER");
    if !s.params().is_empty() {
        utility_option_list(p, s.params(), tag)?;
    }
    match (s.relation(), s.indexname()) {
        (Some(rel), index) => {
            select::plain_rel(p, NodeRef::RangeVar(rel))?;
            if let Some(index) = index {
                p.kw("USING");
                p.name(index, Class::ColId)?;
            }
            Ok(())
        }
        (None, None) => Ok(()),
        (None, Some(_)) => Err(invalid(Some(tag), "an index without a table")),
    }
}

/// PostgreSQL 19's `REPACK` and `CLUSTER` (gram.y L12080-L12182 at
/// REL_19_0):
///
/// ```text
/// REPACK [(option, ...)] [table [(column, ...)]] [USING INDEX [index]]
/// CLUSTER [(option, ...)] [table [USING index]]
/// ```
///
/// REPACK names an index only after a table, and only with `USING
/// INDEX`, which sets `usingindex` (`opt_usingindex`, L1148-L1151 at
/// REL_19_0). CLUSTER always sets it and names no columns; its
/// `VERBOSE` before the table and its `CLUSTER index ON table` give the
/// trees that they give in PostgreSQL 18.
#[cfg(not(feature = "pg18"))]
pub(crate) fn repack_stmt<'a>(p: &mut Printer<'a>, s: View<'a, RepackStmt>) -> R {
    let tag = NodeTag::RepackStmt;
    let cluster = match s.command() {
        RepackCommand::Repack => false,
        RepackCommand::Cluster => true,
        RepackCommand::Undefined | RepackCommand::Vacuumfull => {
            return Err(invalid(Some(tag), "a command that gram.y does not set"));
        }
    };
    if cluster && !s.usingindex() {
        return Err(invalid(Some(tag), "a CLUSTER without an index"));
    }
    p.kw(if cluster { "CLUSTER" } else { "REPACK" });
    if !s.params().is_empty() {
        utility_option_list(p, s.params(), tag)?;
    }
    match s.relation() {
        Some(v) => {
            // `makeVacuumRelation($3, InvalidOid, $4)`, or for CLUSTER a
            // `makeNode(VacuumRelation)` with the table alone.
            if v.oid() != 0 || (cluster && !v.va_cols().is_empty()) {
                return Err(invalid(
                    Some(NodeTag::VacuumRelation),
                    "a table with an OID, or CLUSTER's with columns",
                ));
            }
            let rel = v.relation().ok_or_else(|| {
                invalid(
                    Some(NodeTag::VacuumRelation),
                    "a VacuumRelation without a table",
                )
            })?;
            select::plain_rel(p, NodeRef::RangeVar(rel))?;
            columns(p, v.va_cols());
        }
        None if s.indexname().is_some() => {
            return Err(invalid(Some(tag), "an index without a table"));
        }
        None => {}
    }
    if cluster {
        if let Some(index) = s.indexname() {
            p.kw("USING");
            p.name(index, Class::ColId)?;
        }
    } else if s.usingindex() {
        p.kw("USING INDEX");
        if let Some(index) = s.indexname() {
            p.name(index, Class::ColId)?;
        }
    } else if s.indexname().is_some() {
        return Err(invalid(Some(tag), "an index without USING INDEX"));
    }
    Ok(())
}

/// `REINDEX` (gram.y L9297-L9345):
///
/// ```text
/// REINDEX [(option, ...)] {INDEX | TABLE} table
/// REINDEX [(option, ...)] SCHEMA name
/// REINDEX [(option, ...)] {SYSTEM | DATABASE} [name]
/// ```
///
/// `CONCURRENTLY` after the kind adds the option `concurrently` after
/// those in parentheses, as `(..., CONCURRENTLY)` does, so it prints in
/// the parentheses.
pub(crate) fn reindex_stmt<'a>(p: &mut Printer<'a>, s: View<'a, ReindexStmt>) -> R {
    use ReindexObjectType as K;
    let tag = NodeTag::ReindexStmt;
    p.kw("REINDEX");
    if !s.params().is_empty() {
        utility_option_list(p, s.params(), tag)?;
    }
    match (s.kind(), s.relation(), s.name()) {
        (K::ReindexObjectIndex | K::ReindexObjectTable, Some(rel), None) => {
            p.kw(if s.kind() == K::ReindexObjectIndex {
                "INDEX"
            } else {
                "TABLE"
            });
            select::plain_rel(p, NodeRef::RangeVar(rel))
        }
        (K::ReindexObjectSchema, None, Some(name)) => {
            p.kw("SCHEMA");
            p.name(name, Class::ColId)
        }
        // `opt_single_name` (L1123-L1126).
        (K::ReindexObjectSystem | K::ReindexObjectDatabase, None, name) => {
            p.kw(if s.kind() == K::ReindexObjectSystem {
                "SYSTEM"
            } else {
                "DATABASE"
            });
            match name {
                Some(name) => p.name(name, Class::ColId),
                None => Ok(()),
            }
        }
        _ => Err(invalid(
            Some(tag),
            "a REINDEX whose kind, table and name disagree",
        )),
    }
}

/// The lock modes of `lock_type` (gram.y L12469-L12477; lockdefs.h
/// L36-L45, not vendored), in their words.
const LOCK_MODES: [(i32, &str); 8] = [
    (AccessShareLock, "ACCESS SHARE"),
    (RowShareLock, "ROW SHARE"),
    (RowExclusiveLock, "ROW EXCLUSIVE"),
    (ShareUpdateExclusiveLock, "SHARE UPDATE EXCLUSIVE"),
    (ShareLock, "SHARE"),
    (ShareRowExclusiveLock, "SHARE ROW EXCLUSIVE"),
    (ExclusiveLock, "EXCLUSIVE"),
    (AccessExclusiveLock, "ACCESS EXCLUSIVE"),
];

/// `LOCK` (gram.y L12454-L12481):
///
/// ```text
/// LOCK TABLE table, ... [IN mode MODE] [NOWAIT]
/// ```
///
/// `TABLE` (`opt_table`, L13198-L13200) leaves nothing in the tree, and
/// without `IN ... MODE` the mode is `ACCESS EXCLUSIVE`, which prints as
/// nothing.
pub(crate) fn lock_stmt<'a>(p: &mut Printer<'a>, s: View<'a, LockStmt>) -> R {
    let tag = NodeTag::LockStmt;
    let (_, words) = LOCK_MODES
        .iter()
        .find(|(mode, _)| *mode == s.mode())
        .ok_or_else(|| invalid(Some(tag), "a lock mode that gram.y does not set"))?;
    p.kw("LOCK TABLE");
    relation_expr_list(p, s.relations(), tag)?;
    if s.mode() != AccessExclusiveLock {
        p.kw("IN");
        p.kw(words);
        p.kw("MODE");
    }
    if s.nowait() {
        p.kw("NOWAIT");
    }
    Ok(())
}

/// `TRUNCATE` (gram.y L7126-L7142):
///
/// ```text
/// TRUNCATE table, ... [RESTART IDENTITY] [CASCADE]
/// ```
///
/// `TABLE` leaves nothing in the tree, and `CONTINUE IDENTITY` and
/// `RESTRICT` are the defaults.
pub(crate) fn truncate_stmt<'a>(p: &mut Printer<'a>, s: View<'a, TruncateStmt>) -> R {
    p.kw("TRUNCATE");
    relation_expr_list(p, s.relations(), NodeTag::TruncateStmt)?;
    if s.restart_seqs() {
        p.kw("RESTART IDENTITY");
    }
    drop_behavior(p, s.behavior());
    Ok(())
}

/// `relation_expr_list` (gram.y L13961-L13964): one table or more.
fn relation_expr_list<'a>(p: &mut Printer<'a>, list: ListRef<'a>, tag: NodeTag) -> R {
    if list.is_empty() {
        return Err(invalid(Some(tag), "an empty list of tables"));
    }
    for (i, node) in list.iter().enumerate() {
        if i > 0 {
            p.p(Punct::Comma);
        }
        let Some(NodeRef::RangeVar(rel)) = node else {
            return Err(invalid(Some(tag), "a table that is not a RangeVar"));
        };
        relation_expr(p, rel)?;
    }
    Ok(())
}

/// `REFRESH MATERIALIZED VIEW` (gram.y L4925-L4935):
///
/// ```text
/// REFRESH MATERIALIZED VIEW [CONCURRENTLY] name [WITH NO DATA]
/// ```
///
/// `WITH DATA` is the default (`opt_with_data`, L4853-L4857).
pub(crate) fn refresh_mat_view_stmt<'a>(p: &mut Printer<'a>, s: View<'a, RefreshMatViewStmt>) -> R {
    let tag = NodeTag::RefreshMatViewStmt;
    p.kw("REFRESH MATERIALIZED VIEW");
    if s.concurrent() {
        p.kw("CONCURRENTLY");
    }
    let rel = s
        .relation()
        .ok_or_else(|| invalid(Some(tag), "REFRESH without a view"))?;
    select::plain_rel(p, NodeRef::RangeVar(rel))?;
    if s.skip_data() {
        p.kw("WITH NO DATA");
    }
    Ok(())
}

/// PostgreSQL 18's `CHECKPOINT` (gram.y L2030-L2037), which takes nothing.
#[cfg(feature = "pg18")]
pub(crate) fn check_point_stmt(p: &mut Printer<'_>, _: View<'_, CheckPointStmt>) -> R {
    p.kw("CHECKPOINT");
    Ok(())
}

/// PostgreSQL 19's `CHECKPOINT [(option, ...)]` (gram.y L2100-L2108 at
/// REL_19_0).
#[cfg(not(feature = "pg18"))]
pub(crate) fn check_point_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CheckPointStmt>) -> R {
    p.kw("CHECKPOINT");
    if !s.options().is_empty() {
        utility_option_list(p, s.options(), NodeTag::CheckPointStmt)?;
    }
    Ok(())
}

/// `LOAD 'file'` (gram.y L11368-L11375; `file_name` is an `Sconst`,
/// L17331).
pub(crate) fn load_stmt<'a>(p: &mut Printer<'a>, s: View<'a, LoadStmt>) -> R {
    let file = s
        .filename()
        .ok_or_else(|| invalid(Some(NodeTag::LoadStmt), "LOAD without a file"))?;
    p.kw("LOAD");
    p.string(file);
    Ok(())
}

/// PostgreSQL 19's `WAIT FOR LSN 'lsn' [WITH (option, ...)]` (gram.y
/// L16635-L16649 at REL_19_0).
#[cfg(not(feature = "pg18"))]
pub(crate) fn wait_stmt<'a>(p: &mut Printer<'a>, s: View<'a, WaitStmt>) -> R {
    let tag = NodeTag::WaitStmt;
    let lsn = s
        .lsn_literal()
        .ok_or_else(|| invalid(Some(tag), "WAIT FOR LSN without an LSN"))?;
    p.kw("WAIT FOR LSN");
    p.string(lsn);
    if !s.options().is_empty() {
        p.kw("WITH");
        utility_option_list(p, s.options(), tag)?;
    }
    Ok(())
}

/// `DROP OWNED BY role, ... [CASCADE]` (gram.y L6885-L6894).
pub(crate) fn drop_owned_stmt<'a>(p: &mut Printer<'a>, s: View<'a, DropOwnedStmt>) -> R {
    p.kw("DROP OWNED BY");
    role_list(p, s.roles(), NodeTag::DropOwnedStmt)?;
    drop_behavior(p, s.behavior());
    Ok(())
}

/// `REASSIGN OWNED BY role, ... TO role` (gram.y L6896-L6905).
pub(crate) fn reassign_owned_stmt<'a>(p: &mut Printer<'a>, s: View<'a, ReassignOwnedStmt>) -> R {
    let tag = NodeTag::ReassignOwnedStmt;
    let to = s
        .newrole()
        .ok_or_else(|| invalid(Some(tag), "REASSIGN OWNED without a new owner"))?;
    p.kw("REASSIGN OWNED BY");
    role_list(p, s.roles(), tag)?;
    p.kw("TO");
    role_spec(p, NodeRef::RoleSpec(to))
}
