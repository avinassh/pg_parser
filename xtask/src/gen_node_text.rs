//! `gen-node-text --pg 18` (milestone **M3**).
//!
//! TODO(M3): from the same header metadata as `gen-ast`, emit one writer per
//! node type, choosing the `WRITE_*_FIELD` macro per field exactly as
//! `gen_node_support.pl` does for outfuncs (honour `read_write_ignore`,
//! `custom_read_write`, and the label rules: the struct name upper-cased
//! without underscores, e.g. `A_Expr` is `A_EXPR`, `SelectStmt` is
//! `SELECTSTMT`; check the script for exceptions).

use std::path::Path;

pub fn run(root: &Path, feature: &str) -> super::CmdResult {
    unimplemented!("M3: gen-node-text")
}
