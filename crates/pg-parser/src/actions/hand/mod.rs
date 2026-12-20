//! Hand-written ports of the actions the template translator cannot handle
//! (about 235 multi-statement actions), grouped like gram.y's sections so
//! reviewers can read Rust next to C.
//!
//! Rules for every function here:
//!
//! * One function per gram.y alternative, named `r_<lhs>_<n>` or after what
//!   it does, with a doc comment holding the **signature**, the **gram.y
//!   line** at the pin, and the **SHA-256 of the C action text** from
//!   `actions.manifest` (the registry test compares it).
//! * Keep PostgreSQL's structure and names: same order of side effects, same
//!   helper names (`make_def_elem`, `insert_select_options`, `do_negate`),
//!   same error text. Do not "improve" the C logic; exactness first.
//! * Errors are returned, never panicked: `Err(errors::action_error(..))`.
//! * No recursion over the tree (see `pg_ast::walk`).

pub mod ddl_other;
pub mod ddl_table;
pub mod dml;
pub mod expr;
pub mod json_xml;
pub mod select;
pub mod toplevel;
pub mod utility;
