//! Expressions: `a_expr` (gram.y L14945), `b_expr`, `c_expr`, `columnref`
//! (L16928), `func_application` (L15658), `func_expr`, `case_expr`,
//! `AexprConst`, `Typename` and friends.
//!
//! The hot path of the whole parser lives here; keep these functions small
//! and let M5 decide what to inline.
//!
//! Hazards (docs/design.md, "exactness hazards"):
//! * `a_expr AND a_expr` (L15015) calls `makeAndExpr`, which **appends to
//!   an existing BoolExpr's args in place** to flatten `a AND b AND c`;
//!   same for OR. This is why lists keep their identity (`pg_ast::ListPool`).
//! * `'-' a_expr %prec UMINUS` (L14983, L15463; L13418 for `NumericOnly`)
//!   calls `doNegate`, which rewrites an `A_Const` integer or float **in
//!   place** and moves its location to the minus sign.
//! * `columnref` uses `check_indirection` and `makeColumnRef`, which split
//!   `a.b.c[1].d` into fields and indirection.
//!
//! Every action here is translated or ported below. `tests/parse_oracle.rs`
//! and, on the corpus and the automaton's sentences, `pg-difftest check`
//! compare expressions with the oracle at L0-L3 and in the notices, and
//! find no difference (M3's gate).

use crate::actions::support::*;

/// `linitial(list) = node` (pg_list.h): C overwrites the first cell in
/// place, which allocates nothing and so cannot fail. The callers' lists
/// come from `interval_second`, which has one or two elements.
fn set_linitial(cx: &mut Cx, list: ListId, node: NodeId) -> PgResult<ListId> {
    match cx.ast.lists_mut().items_mut(list).first_mut() {
        Some(first) => {
            *first = Some(node);
            Ok(list)
        }
        None => Err(bug("linitial of NIL")),
    }
}

/// Rule `opt_interval: DAY_P TO interval_second`, sha256 `2fb23e51296d2f1d246148e446298e38f36391651f52136d806255faeeb3ee14`.
///
/// gram.y L14867-L14874. Hand-written because the translator does not
/// assign to `linitial(..)`.
pub fn opt_interval_2012(cx: &mut Cx, rhs: Rhs<'_>) -> PgResult<Slot> {
    let mask =
        interval_mask(DAY) | interval_mask(HOUR) | interval_mask(MINUTE) | interval_mask(SECOND);
    let c = make_int_const(cx, mask, rhs.loc(1));
    Ok(Slot::list(set_linitial(cx, rhs.list(3), c)?))
}

/// Rule `opt_interval: HOUR_P TO interval_second`, sha256 `a3eca08a55eb6cb1d03e3cdce2bcf0f5c106df9864733e929629bab66ca982ba`.
///
/// gram.y L14880-L14886, as [`opt_interval_2012`].
pub fn opt_interval_2014(cx: &mut Cx, rhs: Rhs<'_>) -> PgResult<Slot> {
    let mask = interval_mask(HOUR) | interval_mask(MINUTE) | interval_mask(SECOND);
    let c = make_int_const(cx, mask, rhs.loc(1));
    Ok(Slot::list(set_linitial(cx, rhs.list(3), c)?))
}

/// Rule `opt_interval: MINUTE_P TO interval_second`, sha256 `f8e8189d3c08effacba82a09dfb5991d7a139487d8235f8b2b8e9a994be8a55e`.
///
/// gram.y L14887-L14892, as [`opt_interval_2012`].
pub fn opt_interval_2015(cx: &mut Cx, rhs: Rhs<'_>) -> PgResult<Slot> {
    let mask = interval_mask(MINUTE) | interval_mask(SECOND);
    let c = make_int_const(cx, mask, rhs.loc(1));
    Ok(Slot::list(set_linitial(cx, rhs.list(3), c)?))
}

/// Rule `AexprConst: func_name '(' func_arg_list opt_sort_clause ')' Sconst`, sha256 `aeaa09ad6d0b358a751f21118350d493101663b074b941bd6212f30957068755`.
///
/// gram.y L17387-L17418. Hand-written because C casts each type modifier
/// to `NamedArgExpr *` before it tests whether it is one (L17401-L17403),
/// and an `Id<NamedArgExpr>` cannot hold the other node types.
pub fn aexpr_const_2445(cx: &mut Cx, rhs: Rhs<'_>) -> PgResult<Slot> {
    let t = make_type_name_from_name_list(cx, rhs.list(1));
    let typmods = rhs.list(3);
    for &arg in cx.ast.lists().items(typmods) {
        // IsA reads the tag, so C would crash on a NULL element.
        if let Some(arg) = cx.ast.cast::<NamedArgExpr>(nn(arg)?) {
            return Err(cx
                .error(
                    gram_y::L17404,
                    ERRCODE_SYNTAX_ERROR,
                    "type modifier cannot have parameter name",
                    None,
                    None,
                    cx.ast.get(arg).location,
                )
                .into());
        }
    }
    if !rhs.list(4).is_nil() {
        return Err(cx
            .error(
                gram_y::L17410,
                ERRCODE_SYNTAX_ERROR,
                "type modifier cannot have ORDER BY",
                None,
                None,
                rhs.loc(4),
            )
            .into());
    }
    let tn = cx.ast.get_mut(t);
    tn.typmods = typmods;
    tn.location = rhs.loc(1);
    let c = make_string_const_cast(cx, rhs.str(6), rhs.loc(6), Some(t));
    Ok(Slot::node(Some(c)))
}
