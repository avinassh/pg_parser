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
//!   `<>`, and so is a NULL element (`(<> -1)`);
//! * value nodes print bare: Integer `%d`, Float verbatim, Boolean
//!   `true`/`false`, String `"` + [`out_token`] + `"` (empty string `""`),
//!   BitString via [`out_token`];
//! * strings use [`out_token`], chars [`out_char`], enums `%d` of the C
//!   value, bools `true`/`false`, locations `%d`;
//! * `A_Expr`, `BoolExpr`, `A_Const` and lists have hand-written writers
//!   (`src/special.rs`, `src/write.rs`); every other type is written from
//!   [`pg_ast::NODES`] (labels, field names, order, `WRITE_*_FIELD`
//!   macros) through the field access `gen-node-text` generates
//!   (`generated/pg18/README.md`).
//!
//! The writer is iterative (explicit stack, decision D21): it writes a
//! tree a million levels deep on a 256 KiB thread. PostgreSQL's own
//! `outNode` calls `check_stack_depth()`, so the *oracle* fails to print
//! such a tree (54001, `pg_oracle::ParseVerdict::Accept`'s `node_text` is
//! `Err`); level L2 is then "not comparable", not a mismatch.
//!
//! ## Testing the writer without the parser
//!
//! [`read_list`] and [`read_node`] read node text back into an [`Ast`]: a
//! strict port of read.c's `nodeRead` and readfuncs.c for raw trees. The
//! `oracle` feature's test (`tests/oracle_roundtrip.rs`) has the oracle
//! parse the golden inputs, inputs for `raw_parser`'s other modes and
//! PostgreSQL's regression scripts, reads each tree it prints and writes
//! it again, which must give the same bytes. It needs no grammar action.
//! `tests/golden/pg18/node_text.txt` keeps 69 of those texts for runs without
//! the oracle, and `tests/depth.rs` runs the writer, the reader and
//! [`first_difference`] on trees a million levels deep.
//!
//! [`first_difference`] says where two texts part, as a path through the
//! tree (`[0] {RAWSTMT :stmt {SELECTSTMT :targetList[0] ...`), for L2
//! reports.
//!
//! ## Status
//!
//! | Part | Milestone | State |
//! |---|---|---|
//! | [`out_token`], [`out_char`], `pg_strtok` | M3 | done, unit-tested |
//! | Hand-written writers (`special.rs`, lists) | M3 | done |
//! | [`node_to_string`], [`list_to_string`], generated field access ([`field`]) | M3 | done; byte-equal to the oracle's text for all 51,286 trees it prints for the golden inputs, other parse modes and the regression scripts (`tests/oracle_roundtrip.rs`) |
//! | [`read_list`], [`read_node`] | M3 | done |
//! | [`first_difference`] | M3 | done |

mod diff;
mod fields;
mod list;
mod read;
mod special;
#[cfg(test)]
mod tests;
mod token;
mod write;

#[cfg(feature = "pg18")]
#[rustfmt::skip]
#[path = "../generated/pg18/fields.rs"]
mod generated;

#[cfg(all(feature = "pg19", not(feature = "pg18")))]
#[rustfmt::skip]
#[path = "../generated/pg19/fields.rs"]
mod generated;

#[cfg(not(any(feature = "pg18", feature = "pg19")))]
compile_error!("enable exactly one PostgreSQL version feature of pg-node-text (`pg18` or `pg19`)");
#[cfg(all(feature = "pg18", feature = "pg19"))]
compile_error!(
    "the features `pg18` and `pg19` of pg-node-text are both on; a build targets one major \
     (turn off default features to choose `pg19`)"
);

pub use diff::first_difference;
pub use fields::Field;
pub use read::{ReadError, read_list, read_node};
pub use token::{out_char, out_token};

use pg_ast::{Ast, ListId, NodeId};

use write::Item;

/// Field `i` of `id`, as the writer reads it: position `i` is
/// `pg_ast::NODES[tag].fields[i]`. `None` past its last field, and for
/// the types written by hand (`List`, `A_Const` and the value nodes),
/// whose `fields` are empty. For `pg-difftest coverage`'s count of the
/// fields that hold a value other than their default (TODO.md item 26).
pub fn field(ast: &Ast, id: NodeId, i: usize) -> Option<Field> {
    generated::get(ast, id, i)
}

/// `nodeToStringWithLocations(node)`.
pub fn node_to_string(ast: &Ast, node: Option<NodeId>) -> String {
    let mut out = Vec::new();
    write::out_node(&mut out, ast, Item::Node(node));
    write::into_string(out)
}

/// `nodeToStringWithLocations((Node *) list)`: what `raw_parser`'s result
/// list prints as (the oracle prints its `List *` of RawStmt this way).
pub fn list_to_string(ast: &Ast, list: ListId) -> String {
    let mut out = Vec::new();
    write::out_node(&mut out, ast, Item::List(list));
    write::into_string(out)
}
