//! Hand-written ports of the actions the translator cannot handle
//! (`generated/pg18/UNPORTED.txt` lists what is left), grouped like
//! gram.y's sections so reviewers can read Rust next to C.
//!
//! Rules for every function here:
//!
//! * One `pub fn` per gram.y alternative, named `<lhs>_<rule number>` as
//!   the generated ones are, with the signature
//!   `fn(cx: &mut Cx, rhs: Rhs<'_>) -> PgResult<Slot>` and a doc line that
//!   names the rule and the SHA-256 of its C text in `actions.manifest`:
//!
//!   ```text
//!   /// Rule `select_limit: limit_clause offset_clause`, sha256 `<64 hex digits>`.
//!   ```
//!
//!   `cargo xtask gen-actions` dispatches the rule to the port, in place
//!   of a translation, and fails when the hash no longer matches, i.e.
//!   when gram.y changed the action (so does `tests/action_hashes.rs`).
//! * Keep PostgreSQL's structure and names: same order of side effects,
//!   same helper names (`make_def_elem`, `insert_select_options`,
//!   `do_negate`), same error text. Do not "improve" the C logic; exactness
//!   first.
//! * Errors are returned, never panicked (`return Err(cx.error(..).into())`),
//!   and each `ereport` or `parser_yyerror` site carries a
//!   `// gram.y L<line>` comment with the line of the call, for the
//!   coverage gate (M4), as the generated actions and the runtime's do.
//! * No recursion over the tree (see `pg_ast::walk`).

pub mod ddl_other;
pub mod ddl_table;
pub mod dml;
pub mod expr;
pub mod json_xml;
pub mod select;
pub mod utility;
