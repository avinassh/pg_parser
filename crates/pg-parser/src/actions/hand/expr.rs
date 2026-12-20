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
//! TODO(M3): port the untranslated actions for these nonterminals.
