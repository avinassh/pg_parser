//! Extended statistics: CREATE STATISTICS and ALTER STATISTICS.

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::{AlterStatsStmt, CreateStatsStmt, NodeTag};

use crate::machine::{Printer, R, Role, Sep, invalid};
use crate::out::{Class, Punct};
use crate::parts::{built, raw};
use crate::prec::Ex;

/// `CREATE STATISTICS` (gram.y L4707-L4734):
///
/// ```text
/// CREATE STATISTICS [IF NOT EXISTS] [name] [(kind [, ...])]
///   ON {column | (a_expr)} [, ...] FROM from_list
/// ```
///
/// The name can be left out only without IF NOT EXISTS
/// (`opt_qualified_name`, L1128-L1131). gram.y leaves the comment, the
/// owner and `transformed` unset, which later stages fill in.
pub(crate) fn create_stats_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreateStatsStmt>) -> R {
    let tag = NodeTag::CreateStatsStmt;
    let node: CreateStatsStmt = raw(p.ast, s.id().node(), tag)?;
    let gram = CreateStatsStmt {
        defnames: node.defnames,
        stat_types: node.stat_types,
        exprs: node.exprs,
        relations: node.relations,
        if_not_exists: node.if_not_exists,
        ..Default::default()
    };
    built(
        &node,
        &gram,
        tag,
        "CREATE STATISTICS with a comment, an owner or transformed",
    )?;
    p.kw("CREATE STATISTICS");
    if s.if_not_exists() {
        p.kw("IF NOT EXISTS");
        p.dotted(s.defnames(), Class::ColId, tag)?;
    } else if !s.defnames().is_empty() {
        p.dotted(s.defnames(), Class::ColId, tag)?;
    }
    // `opt_name_list` (L12016-L12019).
    if !s.stat_types().is_empty() {
        p.p(Punct::Open);
        p.list(s.stat_types(), Sep::Comma, Role::Name(Class::ColId));
        p.p(Punct::Close);
    }
    p.kw("ON");
    params(p, s.exprs())?;
    p.kw("FROM");
    if s.relations().is_empty() {
        return Err(invalid(Some(tag), "CREATE STATISTICS without a FROM item"));
    }
    p.list(s.relations(), Sep::Comma, Role::From);
    Ok(())
}

/// `stats_params` (gram.y L4743-L4745): one `stats_param` (L4747-L4765)
/// or more, a column's name or an expression. An expression prints in
/// brackets, which give a `func_expr_windowless` the tree it has without
/// them.
fn params<'a>(p: &mut Printer<'a>, params: ListRef<'a>) -> R {
    let tag = NodeTag::CreateStatsStmt;
    if params.is_empty() {
        return Err(invalid(
            Some(tag),
            "CREATE STATISTICS without a column or an expression",
        ));
    }
    for (i, param) in params.iter().enumerate() {
        if i > 0 {
            p.p(Punct::Comma);
        }
        let e = match param {
            Some(NodeRef::StatsElem(e)) => e,
            Some(other) => {
                return Err(invalid(
                    Some(other.tag()),
                    "a statistics parameter that is not a StatsElem",
                ));
            }
            None => return Err(invalid(Some(tag), "a statistics parameter that is NULL")),
        };
        match (e.name(), e.expr()) {
            (Some(name), None) => p.name(name, Class::ColId)?,
            (None, Some(expr)) => {
                p.p(Punct::Open);
                p.node(expr, Role::Expr(Ex::TOP));
                p.p(Punct::Close);
            }
            _ => {
                return Err(invalid(
                    Some(NodeTag::StatsElem),
                    "a StatsElem with both a name and an expression, or neither",
                ));
            }
        }
    }
    Ok(())
}

/// `ALTER STATISTICS [IF EXISTS] name SET STATISTICS {integer | DEFAULT}`
/// (gram.y L4775-L4794, with `set_statistics_value`, L3135-L3138).
pub(crate) fn alter_stats_stmt<'a>(p: &mut Printer<'a>, s: View<'a, AlterStatsStmt>) -> R {
    let tag = NodeTag::AlterStatsStmt;
    p.kw("ALTER STATISTICS");
    if s.missing_ok() {
        p.kw("IF EXISTS");
    }
    p.dotted(s.defnames(), Class::ColId, tag)?;
    p.kw("SET STATISTICS");
    match s.stxstattarget() {
        None => p.kw("DEFAULT"),
        // `SignedIconst`, whose `- Iconst` reaches -2147483647 at most.
        Some(NodeRef::Integer(i)) if i.ival() != i32::MIN => p.int(i64::from(i.ival())),
        Some(_) => {
            return Err(invalid(
                Some(tag),
                "a statistics target that is no SignedIconst",
            ));
        }
    }
    Ok(())
}
