//! SQL/JSON (`json_value_expr` L17058 and the JSON_TABLE, JSON_OBJECT,
//! JSON_ARRAY, IS JSON productions; makefuncs `makeJsonFormat`,
//! `makeJsonValueExpr`, `makeJsonBehavior`, `makeJsonKeyValue`,
//! `makeJsonIsPredicate`, `makeJsonTablePathSpec`) and SQL/XML (`xml_*`,
//! `makeXmlExpr`).
//!
//! `FORMAT JSON` relies on the filter's `FORMAT_LA` rewrite.
//!
//! Every action here is translated or ported below. `pg-difftest check`
//! compares these statements with the oracle at L0-L3 and in the notices,
//! class by class, and finds no difference (M3's gate).

use crate::actions::support::*;

/// Rule `json_table: JSON_TABLE '(' json_value_expr ',' a_expr json_table_path_name_opt json_passing_clause_opt COLUMNS '(' json_table_column_definition_list ')' json_on_error_clause_opt ')'`, sha256 `9571be604278e3538d53e574890b2a164c386c3959ded54a8a3d58e99fc651bd`.
///
/// gram.y L14304-L14329. Hand-written because the translator does not
/// read `val.node.type` and `val.sval.sval`, members of `A_Const`'s
/// union.
pub fn json_table_1921(cx: &mut Cx, rhs: Rhs<'_>) -> PgResult<Slot> {
    let n = cx.ast.alloc(JsonTable::default());
    let context_item = cast_opt::<JsonValueExpr>(cx, rhs.node(3))?;
    cx.ast.get_mut(n).context_item = context_item;
    // `!IsA($5, A_Const) || castNode(A_Const, $5)->val.node.type !=
    // T_String`: a NULL constant's union reads as tag 0, so it fails too.
    let path = rhs.node(5);
    let pathstring = if is_a::<AConst>(cx, path)? {
        match cx.ast.get(cast::<AConst>(cx, path)?).val {
            Some(Value::String(s)) => Some(s.sval),
            _ => None,
        }
    } else {
        None
    };
    let Some(pathstring) = pathstring else {
        return Err(cx
            .error(
                gram_y::L14317,
                ERRCODE_FEATURE_NOT_SUPPORTED,
                "only string constants are supported in JSON_TABLE path specification",
                None,
                None,
                rhs.loc(5),
            )
            .into());
    };
    let pathspec =
        make_json_table_path_spec(cx, Some(pathstring), rhs.str(6), rhs.loc(5), rhs.loc(6));
    let on_error = cast_opt::<JsonBehavior>(cx, rhs.node(12))?;
    let t = cx.ast.get_mut(n);
    t.pathspec = Some(pathspec);
    t.passing = rhs.list(7);
    t.columns = rhs.list(10);
    t.on_error = on_error;
    t.location = rhs.loc(1);
    Ok(Slot::node(Some(n.node())))
}
