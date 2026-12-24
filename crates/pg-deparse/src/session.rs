//! The session's statements: SET, RESET and SHOW, ALTER SYSTEM, SET
//! CONSTRAINTS and DISCARD.

use pg_ast::view::View;
use pg_ast::{
    AlterSystemStmt, ConstraintsSetStmt, DiscardMode, DiscardStmt, NodeTag, VariableSetKind,
    VariableSetStmt, VariableShowStmt,
};

use crate::machine::{Printer, R, invalid};
use crate::out::Punct;
use crate::parts::{generic_set, reset_rest, set_rest, var_name};
use crate::select;

/// Whether a `VariableSetStmt` is RESET's (`reset_rest`, gram.y
/// L1902-L1951), not SET's.
fn is_reset(v: View<'_, VariableSetStmt>) -> bool {
    matches!(
        v.kind(),
        VariableSetKind::VarReset | VariableSetKind::VarResetAll
    )
}

/// `SET [LOCAL] set_rest` and `RESET reset_rest` (`VariableSetStmt`,
/// gram.y L1606-L1628, and `VariableResetStmt`, L1898-L1900). `SET
/// SESSION` builds the tree of `SET`, and RESET leaves `is_local` unset.
pub(crate) fn variable_set_stmt<'a>(p: &mut Printer<'a>, v: View<'a, VariableSetStmt>) -> R {
    if is_reset(v) {
        if v.is_local() {
            return Err(invalid(
                Some(NodeTag::VariableSetStmt),
                "a RESET that is local",
            ));
        }
        p.kw("RESET");
        return reset_rest(p, v);
    }
    p.kw(if v.is_local() { "SET LOCAL" } else { "SET" });
    set_rest(p, v)
}

/// `SHOW` and a setting's name (`VariableShowStmt`, gram.y
/// L1966-L2002). `TIME ZONE`, `TRANSACTION ISOLATION LEVEL` and
/// `SESSION AUTHORIZATION` build the trees of `timezone`,
/// `transaction_isolation` and `session_authorization`, and `"all"`
/// that of `ALL`, which prints.
pub(crate) fn variable_show_stmt<'a>(p: &mut Printer<'a>, s: View<'a, VariableShowStmt>) -> R {
    let tag = NodeTag::VariableShowStmt;
    let name = s
        .name()
        .ok_or_else(|| invalid(Some(tag), "SHOW without a name"))?;
    p.kw("SHOW");
    if name == "all" {
        p.kw("ALL");
        return Ok(());
    }
    var_name(p, name, tag)
}

/// `ALTER SYSTEM SET generic_set` and `ALTER SYSTEM RESET generic_reset`
/// (`AlterSystemStmt`, gram.y L11593-L11608). `reset_rest`'s own forms
/// build the trees of names that `generic_reset` takes, so RESET prints
/// as the statement's does.
pub(crate) fn alter_system_stmt<'a>(p: &mut Printer<'a>, s: View<'a, AlterSystemStmt>) -> R {
    let v = s.setstmt().ok_or_else(|| {
        invalid(
            Some(NodeTag::AlterSystemStmt),
            "ALTER SYSTEM without a setting",
        )
    })?;
    if v.is_local() {
        return Err(invalid(
            Some(NodeTag::VariableSetStmt),
            "SET LOCAL in ALTER SYSTEM",
        ));
    }
    p.kw("ALTER SYSTEM");
    if is_reset(v) {
        p.kw("RESET");
        reset_rest(p, v)
    } else {
        p.kw("SET");
        generic_set(p, v)
    }
}

/// `SET CONSTRAINTS` (`ConstraintsSetStmt`, gram.y L2005-L2024): `ALL`,
/// which leaves no list, or the constraints' names, which
/// `qualified_name_list` (L17297-L17300) makes `RangeVar`s, then
/// `DEFERRED` or `IMMEDIATE`.
pub(crate) fn constraints_set_stmt<'a>(p: &mut Printer<'a>, s: View<'a, ConstraintsSetStmt>) -> R {
    p.kw("SET CONSTRAINTS");
    let constraints = s.constraints();
    if constraints.is_empty() {
        p.kw("ALL");
    }
    for (i, node) in constraints.iter().enumerate() {
        let node = node.ok_or_else(|| {
            invalid(
                Some(NodeTag::ConstraintsSetStmt),
                "a constraint that is NULL",
            )
        })?;
        if i > 0 {
            p.p(Punct::Comma);
        }
        select::plain_rel(p, node)?;
    }
    p.kw(if s.deferred() {
        "DEFERRED"
    } else {
        "IMMEDIATE"
    });
    Ok(())
}

/// `DISCARD` (`DiscardStmt`, gram.y L2046-L2083). `TEMPORARY` builds
/// the tree of `TEMP`.
pub(crate) fn discard_stmt(p: &mut Printer<'_>, s: View<'_, DiscardStmt>) -> R {
    p.kw(match s.target() {
        DiscardMode::DiscardAll => "DISCARD ALL",
        DiscardMode::DiscardPlans => "DISCARD PLANS",
        DiscardMode::DiscardSequences => "DISCARD SEQUENCES",
        DiscardMode::DiscardTemp => "DISCARD TEMP",
    });
    Ok(())
}
