//! `NodeRef`: the borrow-based view turso's translator will consume.
//!
//! Milestone **M6** (`docs/design.md`, last part of "The flat AST"). turso's
//! translator (`postgres/parser/translator.rs` in tursodatabase/turso, about
//! 18k lines) matches on pg_query.rs's protobuf enum, e.g.
//! `Some(NodeEnum::AExpr(e))`, and reads snake_case fields. The generated view
//! mirrors that surface so the port is mostly a codemod:
//!
//! ```ignore
//! match ast.view(id) {
//!     NodeRef::AExpr(e) => { let op = e.name(); let l = e.lexpr(); ... }
//!     NodeRef::ColumnRef(c) => { for f in c.fields() { ... } }
//!     _ => ...
//! }
//! ```
//!
//! * `View<'a, T>` wraps `(&'a Ast, Id<T>)`; its generated accessors return
//!   `Option<NodeRef<'a>>` for node fields, `ListRef<'a>` (an iterator of
//!   `NodeRef<'a>`) for lists, `Option<&'a str>` for strings, and plain
//!   values otherwise.
//! * The storage layout stays private: changing the arena never touches
//!   turso.
//! * Enum integers must be re-checked against PostgreSQL's C values (turso
//!   may compare them numerically today).
//!
//! TODO(M6): generate `NodeRef`/`View` accessors (`generated/pg18/view.rs`)
//! and list the ~54 variants turso uses today in a compatibility test.

use std::marker::PhantomData;

use crate::ast::Ast;
use crate::ids::Id;

/// A typed node plus the arena it lives in.
pub struct View<'a, T> {
    pub ast: &'a Ast,
    pub id: Id<T>,
}

impl<T> Clone for View<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for View<'_, T> {}

/// One variant per node type, each holding a [`View`].
#[non_exhaustive]
pub enum NodeRef<'a> {
    /// PLACEHOLDER(M6): removed when the generator emits the real variants.
    Placeholder(PhantomData<&'a ()>),
}
