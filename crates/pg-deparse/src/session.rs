//! The session's statements: SET, RESET and SHOW, ALTER SYSTEM, SET
//! CONSTRAINTS, DISCARD, and the statements that control transactions.

use pg_ast::view::View;
use pg_ast::{
    AlterSystemStmt, ConstraintsSetStmt, DiscardMode, DiscardStmt, NodeTag, TransactionStmt,
    TransactionStmtKind as Kind, VariableSetKind, VariableSetStmt, VariableShowStmt,
};

use crate::machine::{Printer, R, invalid};
use crate::out::{Class, Punct};
use crate::parts::{generic_set, reset_rest, set_rest, transaction_modes, var_name};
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

/// What a kind of `TransactionStmt` sets besides its kind: the others
/// stay as `makeNode` left them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sets {
    /// BEGIN's and START TRANSACTION's modes, which may be none.
    Modes,
    /// COMMIT's and ROLLBACK's `AND CHAIN`, which may be false.
    Chain,
    /// A savepoint's name.
    Savepoint,
    /// A prepared transaction's identifier.
    Gid,
}

/// The statements that control transactions (`TransactionStmt`, gram.y
/// L11096-L11208, and `TransactionStmtLegacy`, L11210-L11230):
///
/// ```text
/// BEGIN [mode, ...]                  START TRANSACTION [mode, ...]
/// COMMIT [AND CHAIN]                 ROLLBACK [AND CHAIN]
/// SAVEPOINT name                     RELEASE SAVEPOINT name
/// ROLLBACK TO SAVEPOINT name         PREPARE TRANSACTION 'gid'
/// COMMIT PREPARED 'gid'              ROLLBACK PREPARED 'gid'
/// ```
///
/// `END` builds the tree of `COMMIT`, `ABORT` that of `ROLLBACK`, and
/// `WORK` or `TRANSACTION` after them, `AND NO CHAIN`, and `SAVEPOINT`
/// after `RELEASE` and `ROLLBACK TO` leave nothing in it. BEGIN is
/// `TransactionStmtLegacy`'s, which only `toplevel_stmt` takes
/// (L986-L989), so a function's body refuses it (func.rs).
pub(crate) fn transaction_stmt<'a>(p: &mut Printer<'a>, s: View<'a, TransactionStmt>) -> R {
    let tag = NodeTag::TransactionStmt;
    let kind = s.kind();
    let sets = match kind {
        Kind::TransStmtBegin | Kind::TransStmtStart => Sets::Modes,
        Kind::TransStmtCommit | Kind::TransStmtRollback => Sets::Chain,
        Kind::TransStmtSavepoint | Kind::TransStmtRelease | Kind::TransStmtRollbackTo => {
            Sets::Savepoint
        }
        Kind::TransStmtPrepare
        | Kind::TransStmtCommitPrepared
        | Kind::TransStmtRollbackPrepared => Sets::Gid,
    };
    let options = s.options();
    if (sets != Sets::Modes && !options.is_empty())
        || (sets != Sets::Chain && s.chain())
        || (sets != Sets::Savepoint && s.savepoint_name().is_some())
        || (sets != Sets::Gid && s.gid().is_some())
    {
        return Err(invalid(
            Some(tag),
            "a field that the statement's kind does not set",
        ));
    }
    p.kw(match kind {
        Kind::TransStmtBegin => "BEGIN",
        Kind::TransStmtStart => "START TRANSACTION",
        Kind::TransStmtCommit => "COMMIT",
        Kind::TransStmtRollback => "ROLLBACK",
        Kind::TransStmtSavepoint => "SAVEPOINT",
        Kind::TransStmtRelease => "RELEASE SAVEPOINT",
        Kind::TransStmtRollbackTo => "ROLLBACK TO SAVEPOINT",
        Kind::TransStmtPrepare => "PREPARE TRANSACTION",
        Kind::TransStmtCommitPrepared => "COMMIT PREPARED",
        Kind::TransStmtRollbackPrepared => "ROLLBACK PREPARED",
    });
    match sets {
        Sets::Modes if !options.is_empty() => transaction_modes(p, options, tag)?,
        Sets::Modes => {}
        Sets::Chain => {
            if s.chain() {
                p.kw("AND CHAIN");
            }
        }
        Sets::Savepoint => p.req_name(s.savepoint_name(), tag, Class::ColId)?,
        Sets::Gid => {
            let gid = s
                .gid()
                .ok_or_else(|| invalid(Some(tag), "a prepared transaction without its name"))?;
            p.string(gid);
        }
    }
    Ok(())
}
