//! The session's statements: SET, RESET and SHOW, and ALTER SYSTEM.

use pg_ast::view::View;
use pg_ast::{AlterSystemStmt, NodeTag, VariableSetKind, VariableSetStmt, VariableShowStmt};

use crate::machine::{Printer, R, invalid};
use crate::parts::{generic_set, reset_rest, set_rest, var_name};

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
