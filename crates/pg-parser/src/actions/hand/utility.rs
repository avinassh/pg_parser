//! Utility statements: SET/RESET/SHOW (`VariableSetStmt` L1606), GRANT
//! (L7640, grammar-private `PrivTarget`), EXPLAIN (L12049), VACUUM/ANALYZE,
//! transactions, LOCK, prepared statements, cursors, LISTEN/NOTIFY, IMPORT
//! FOREIGN SCHEMA (grammar-private `ImportQual`).
//!
//! Every action here is translated or ported below. `pg-difftest check`
//! compares these statements with the oracle at L0-L3 and in the notices,
//! class by class, and finds no difference (M3's gate).

use crate::actions::support::*;

/// Rule `zone_value: ConstInterval Sconst opt_interval`, sha256 `57359f1ce225ed9117933d1723c064c0a635a6707266918d0454c3c0e1c9f319`.
///
/// gram.y L1857-L1873. Hand-written because the translator does not read
/// `n->val.ival.ival`, a member of `A_Const`'s union.
pub fn zone_value_238(cx: &mut Cx, rhs: Rhs<'_>) -> PgResult<Slot> {
    let t = cast_opt::<TypeName>(cx, rhs.typnam(1))?;
    let range = rhs.list(3);
    if !range.is_nil() {
        let n = cast_opt::<AConst>(cx, linitial(cx, range)?)?;
        // C reads the union as an Integer whatever it holds; opt_interval
        // only ever puts makeIntConst's A_Const first.
        let ival = match cx.ast.get(nn(n)?).val {
            Some(Value::Integer(i)) => i.ival,
            _ => return Err(bug("an opt_interval list without an Integer first")),
        };
        if (ival & !(interval_mask(HOUR) | interval_mask(MINUTE))) != 0 {
            return Err(cx
                .error(
                    gram_y::L1866,
                    ERRCODE_SYNTAX_ERROR,
                    "time zone interval must be HOUR or HOUR TO MINUTE",
                    None,
                    None,
                    rhs.loc(3),
                )
                .into());
        }
    }
    cx.ast.get_mut(nn(t)?).typmods = range;
    Ok(Slot::node(Some(make_string_const_cast(
        cx,
        rhs.str(2),
        rhs.loc(2),
        t,
    ))))
}
