//! `gen-ast --pg 18` (milestone **M3**).
//!
//! TODO(M3):
//! 1. Read parsenodes.h, primnodes.h, value.h (and the enums they use from
//!    nodes.h, lockoptions.h, ...) with `c_header`.
//! 2. Keep the node types gram.y can construct: start from every `makeNode(X)`
//!    and `make*` constructor in gram.y and makefuncs.c, then close over
//!    field types (about 215 in PG 18). Print the skipped list.
//! 3. Map fields per the table in `crates/pg-ast/src/lib.rs`; names per its
//!    "Naming" section; `Default` = zero (`makeNode`).
//! 4. Emit the files listed in `crates/pg-ast/generated/<pg>/README.md`,
//!    skipping the hand-written types (`A_Const`, value nodes).

use std::path::Path;

pub fn run(root: &Path, feature: &str) -> super::CmdResult {
    unimplemented!("M3: gen-ast")
}
