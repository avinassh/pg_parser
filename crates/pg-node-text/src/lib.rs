//! # pg-node-text
//!
//! Writes a [`pg_ast`] tree as PostgreSQL's `nodeToStringWithLocations` text
//! (outfuncs.c, PG 17+: real locations instead of -1), so `pg-difftest` can
//! compare our tree with the oracle's **byte for byte** (level L2). Test-only:
//! nothing in the parser depends on it.
//!
//! ```text
//! ({RAWSTMT :stmt {SELECTSTMT :distinctClause <> ... :targetList ({RESTARGET
//!   :name <> :indirection <> :val {A_CONST :val 1 :location 7} :location 7})
//!   ...} :stmt_location 0 :stmt_len 0})
//! ```
//!
//! Format rules (outfuncs.c at the pin):
//!
//! * a node is `{LABEL` + ` :field value` per field + `}`; `NULL` is `<>`;
//! * a node list is `(` + elements separated by single spaces + `)`; NIL is
//!   `<>`;
//! * value nodes print bare: Integer `%d`, Float verbatim, Boolean
//!   `true`/`false`, String `"` + [`out_token`] + `"` (empty string `""`),
//!   BitString via [`out_token`];
//! * strings use [`out_token`], chars [`out_char`], enums `%d` of the C
//!   value, bools `true`/`false`, locations `%d`;
//! * `A_Expr`, `BoolExpr`, `A_Const` and lists have custom writers
//!   ([`special`]); everything else is generated from header metadata
//!   (`generated/pg18/README.md`).
//!
//! The writer is iterative (explicit stack): trees can be 10,000 deep.
//! Note that PostgreSQL's own `outNode` calls `check_stack_depth()`, so the
//! *oracle* may fail to print very deep trees; `pg-difftest` must treat
//! that as "L2 not comparable", not as a mismatch (TODO(M3)).
//!
//! ## Status
//!
//! | Part | Milestone | State |
//! |---|---|---|
//! | [`out_token`], [`out_char`] | M3 | done, unit-tested |
//! | Custom writers ([`special`]) | M3 | stub |
//! | [`node_to_string`], [`list_to_string`], generated writers | M3 | stub; needs `gen-ast` and `gen-node-text` |

// Skeleton allowance. TODO(M3): remove once the writer is implemented.
#![allow(unused_variables, dead_code, clippy::ptr_arg)]

pub mod special;
pub mod token;

pub use token::{out_char, out_token};

use pg_ast::{Ast, ListId, NodeId};

/// `nodeToStringWithLocations(node)`.
pub fn node_to_string(ast: &Ast, node: Option<NodeId>) -> String {
    // TODO(M3): explicit work stack of "write literal", "write node",
    // "write list element separator", driven by the generated per-type
    // writers and `special`.
    unimplemented!("M3: node_to_string")
}

/// `nodeToStringWithLocations((Node *) list)`: what `raw_parser`'s result
/// list prints as (the oracle prints its `List *` of RawStmt this way).
pub fn list_to_string(ast: &Ast, list: ListId) -> String {
    unimplemented!("M3: list_to_string")
}
