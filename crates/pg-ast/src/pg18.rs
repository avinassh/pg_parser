//! PostgreSQL 18 node types (pin: `REL_18_7`, see `/pins.tsv`).
//!
//! `cargo xtask gen-ast --pg 18` writes them into `generated/pg18/`, whose
//! README describes each file; this module declares those files.
//! `node_enum.rs` implements [`NodeKind`](crate::NodeKind) through the two
//! macros of `node_macros.rs`, which every major shares.
//! The files are modules (`#[path]`) rather than `include!`s, because rustc
//! rejects inner attributes in an `include!`d file (pg-grammar-tables found
//! that out; `generated/pg18/README.md` there).

#[rustfmt::skip]
#[path = "../generated/pg18/nodes.rs"]
mod nodes;

// C's enumerators share prefixes (`SETOP_NONE`, `SETOP_UNION`), and the
// variants keep them, as pg_query.rs does.
#[rustfmt::skip]
#[allow(clippy::enum_variant_names)]
#[path = "../generated/pg18/enums.rs"]
mod enums;

#[rustfmt::skip]
#[path = "../generated/pg18/node_enum.rs"]
mod node_enum;

#[rustfmt::skip]
#[path = "../generated/pg18/children.rs"]
mod children;

#[rustfmt::skip]
#[path = "../generated/pg18/equal.rs"]
mod equal;

#[rustfmt::skip]
#[path = "../generated/pg18/meta.rs"]
mod meta;

#[rustfmt::skip]
#[path = "../generated/pg18/view.rs"]
mod view;

pub(crate) use children::{children_of, copy_node};
pub use enums::*;
pub(crate) use equal::equal_node;
pub use meta::{ENUMS, NODES};
pub use node_enum::{BigNodes, Node, NodeTag};
pub use nodes::*;
pub use view::NodeRef;
