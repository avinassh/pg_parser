//! Runtime helpers the actions call: ports of the `makefuncs.c` and
//! `value.c` constructors ([`makefuncs`]), the static functions of gram.y's
//! epilogue ([`epilogue`]), the raw-node subset of `exprLocation`
//! ([`mod@expr_location`]), the few other backend functions and macros gram.y
//! reaches ([`backend`]), and the grammar-private structs
//! ([`gram_private`]).
//!
//! Every helper is re-exported here, so generated and hand-written actions
//! need one import, `use crate::runtime::*;` (plus `use crate::errors::*;`
//! for the `ERRCODE_*` constants).
//!
//! # Conventions
//!
//! These signatures are the contract between the helpers and the actions
//! that `cargo xtask gen-actions` translates from gram.y's C, so they follow
//! rules a translator can apply without knowing each helper.
//!
//! ## Names and the first doc line
//!
//! A helper keeps PostgreSQL's name in snake_case: `makeColumnRef` is
//! `make_column_ref`, `makeSimpleA_Expr` is `make_simple_a_expr`,
//! `doNegate` is `do_negate`, `SystemFuncName` is `system_func_name`,
//! `processCASbits` is `process_cas_bits`, `intVal` is `int_val`,
//! `INTERVAL_MASK` is `interval_mask`. Its first doc line names the C
//! function in backticks and cites the vendored file and lines, exactly in
//! this form, so that a generator can find a helper by its C name:
//!
//! ```text
//! /// `makeColumnRef` (gram.y L18724-L18774).
//! ```
//!
//! The range runs from the line of the return type to the closing brace.
//! Files are named as in the vendored tree (`gram.y`, `makefuncs.c`,
//! `value.c`, `value.h`, `nodeFuncs.c`), with the directory where two
//! vendored files share a name (`utils/timestamp.h`); the two functions
//! from files that are not vendored (`define.c`, `namespace.c`) cite the
//! pinned source that the oracle builds (decision D27).
//!
//! ## Parameters
//!
//! The context comes first: `cx: &mut Cx` when the helper builds or changes
//! anything, `cx: &Cx` when it only reads (checks and error builders); a
//! `&mut Cx` argument coerces to `&Cx`. Then come C's parameters in C's
//! order, without `core_yyscan_t yyscanner`. Their types map as decision
//! D28 maps fields:
//!
//! | C | Rust |
//! |---|---|
//! | `Node *`, `Expr *` | `Option<NodeId>` |
//! | concrete `T *` (`TypeName *`) | `Option<Id<T>>` |
//! | `List *` | `ListId` (`NIL` is [`pg_ast::ListId::NIL`]) |
//! | `char *` | `Option<StrId>` |
//! | `int location` and other `ParseLoc`s | `Loc` |
//! | enums | pg_ast's enums (`AExprKind`, `BoolExprType`, ...) |
//! | `int`, `int32`, `bool`, `Oid` | `i32`, `i32`, `bool`, `u32` |
//! | `char` | `u8` |
//! | out-parameters (`List **`, `CollateClause **`, `bool *`) | `&mut ListId`, `&mut Option<Id<T>>`, `&mut bool`; a `bool *` that may be NULL is `Option<&mut bool>` |
//!
//! Pointer parameters are `Option` even where gram.y never passes NULL, so
//! that a `$n` from a slot accessor (`rhs.node(2)`, `rhs.str(1)`) is passed
//! as it is. Departures from this table are listed in the helper's docs
//! under "Departs from the C signature". They are of these kinds:
//!
//! * a `const char *` that only feeds a message (`processCASbits`'s
//!   `constrType`, `base_yyerror`'s `msg`) is `&str`, since gram.y passes a
//!   literal there;
//! * a pointer to a gram.y-private struct (`SelectLimit *`) passes the
//!   struct by value, as [`gram_private`] allows;
//! * a helper that needs only the tree (`expr_location`) takes `&Ast`, so it
//!   also works after the parse;
//! * a macro over constants (`interval_mask`) takes no context;
//! * a parameter C ignores (`base_yyerror`'s `yylloc`) is dropped, and
//!   state C reaches through a pointer to the scanner's extra data
//!   (`parser_init`'s `base_yy_extra_type *`) is the context's;
//! * a `char *` result that only goes into an error message
//!   (`NameListToString`) is a `String`.
//!
//! ## Returns
//!
//! * `PgResult<T>` only where the C function can raise an ERROR: an
//!   `ereport`, a `parser_yyerror`, or a computed string (`psprintf`, which
//!   can run out of memory in C and out of `u32` heap offsets here,
//!   [`crate::context::Cx::push_str`]). Plain `T` otherwise.
//! * A plain `NodeId`, `Id<T>` or `ListId`, not an `Option`, wherever C never
//!   returns NULL. C's return type decides between them: `Node *` and
//!   `Expr *` give `NodeId`, `TypeName *` gives `Id<TypeName>`, `String *`
//!   gives `Id<PgString>`. Convert with `.node()` (C's `(Node *)` cast) and
//!   `Some(..)` where a `Node *` is expected.
//!
//! ## Behaviour
//!
//! * **Fields.** A constructor sets, field by field, exactly what C sets and
//!   leaves the rest at `makeNode`'s zero (`T::default()`, decision D12).
//!   Locations included: some constructors set -1, some take a location,
//!   some leave 0.
//! * **In-place mutation.** Where C changes a node or list it was given, the
//!   port changes the same node or list (`make_and_expr` appends to an
//!   existing BoolExpr's `args`, `do_negate` rewrites an `A_Const`,
//!   `insert_select_options` fills in an existing SelectStmt), since others
//!   may hold the same id.
//! * **Errors** have C's text byte for byte, its SQLSTATE, detail, hint and
//!   cursor, through [`crate::context::Cx::error`] and
//!   [`crate::context::Cx::parser_yyerror`]. Each ported `ereport` has a
//!   `// gram.y L<line>` comment for the coverage gate ([`crate::errors`]).
//! * **Trust in the grammar.** Where C casts without checking
//!   (`(FunctionParameter *) lfirst(l)`, `castNode`, `strVal`), the grammar
//!   guarantees the node type. The port checks the type anyway, since it
//!   must to read fields safely. A mismatch, which only an action bug can
//!   cause, is read as NULL or zero, and debug builds assert on it so that
//!   tests and fuzzing find such a bug; it is not a PostgreSQL error.
//! * **No recursion** over trees or lists (decision D21): `expr_location`
//!   and every other walk use explicit stacks or loops.
//!
//! ## Calling helpers from actions
//!
//! Rust does not allow `f(cx, cx.const_str("x"))` or `f(cx, g(cx))`: the
//! first argument already borrows `cx` mutably. Evaluate inner calls into
//! locals first, in C's order of evaluation where it matters:
//!
//! ```ignore
//! // $$ = makeDefElem("password", (Node *) makeString($2), @1);
//! let name = cx.const_str("password");
//! let arg = make_string(cx, rhs.str(2));
//! Slot::node(Some(make_def_elem(cx, Some(name), Some(arg.node()), rhs.loc(1)).node()))
//! ```

pub mod backend;
pub mod epilogue;
pub mod expr_location;
pub mod gram_private;
pub mod makefuncs;

pub use backend::*;
pub use epilogue::*;
pub use expr_location::*;
pub use makefuncs::*;

use pg_ast::{Ast, ListId, NodeId, StrId};

use crate::context::Cx;

/// A `char *` that C may store as NULL in a field pg-ast keeps as a plain
/// [`StrId`] (`String.sval`, `Float.fval`): gram.y never passes NULL there
/// ([`makefuncs`] module docs), so `None` is an action bug, read as the
/// empty string.
pub(crate) fn text_or_empty(cx: &mut Cx, s: Option<StrId>) -> StrId {
    debug_assert!(s.is_some(), "NULL string where gram.y never passes one");
    match s {
        Some(s) => s,
        None => cx.const_str(""),
    }
}

/// `list_nth(list, n)` (`linitial` is n = 0): the element, `None` for a
/// NULL element, and `None` past the end too, where C would assert and
/// `ListPool::nth` panics, so that a grammar mismatch reads as NULL.
pub(crate) fn nth(ast: &Ast, list: ListId, n: usize) -> Option<NodeId> {
    ast.lists().items(list).get(n).copied().flatten()
}
