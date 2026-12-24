//! The session's statements: SET, RESET and SHOW.

use pg_ast::view::View;
use pg_ast::{NodeTag, VariableSetKind, VariableSetStmt, VariableShowStmt};

use crate::machine::{Printer, R, invalid};
use crate::parts::{reset_rest, set_rest, var_name};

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
