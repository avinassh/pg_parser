//! gram.y's semantic actions.
//!
//! PG 18 has 3,434 rule alternatives: about 1,155 without an action (Bison's
//! default `$$ = $1`) and 2,279 with one (about 11.2k lines of C). Most are
//! translated by `cargo xtask gen-actions` from 15 or so templates into
//! `generated/`; the rest (about 235 multi-statement actions, plus the
//! epilogue helpers in [`crate::runtime`]) are ported by hand into `hand/`.
//! See `docs/design.md`, "Actions and the flat AST", and
//! `docs/research/actions_and_ast.md`.
//!
//! ## Keyed by signature and hash, never by rule number
//!
//! Every action carries its rule signature (`"CallStmt: CALL
//! func_application"`, spelled like Bison's `--report` output) and the hash
//! of the C action text from `pg-grammar-tables/generated/pg18/actions.manifest`.
//! The [`registry`] maps rule numbers to actions by signature at generation
//! time, and a test fails when a hand-written action's hash no longer
//! matches the manifest, i.e. when gram.y changed under it (TODO(M3):
//! `tests/action_hashes.rs`).
//!
//! ## Dispatch
//!
//! One generated `match rule { ... }` over the 2,279 action rules calling
//! out-of-line functions grouped by nonterminal, with a fallthrough that
//! returns `$1` (the prototype measured this at about the speed of full
//! inlining, without the 4x compile time). `#[inline]` only on a hand-picked
//! hot list (`a_expr` operators, `columnref`, `target_el`), decided in M5.

pub mod generated;
pub mod hand;

use pg_ast::{ListId, Loc, NodeId, StrId};
use pg_lexer::PgResult;

use crate::context::Cx;
use crate::slot::Slot;

/// `$1..$n` and `@1..@n` of the rule being reduced, 1-based like gram.y.
#[derive(Clone, Copy)]
pub struct Rhs<'a> {
    pub values: &'a [Slot],
    pub locs: &'a [i32],
}

impl Rhs<'_> {
    /// `$k` as `Node *`.
    pub fn node(&self, k: usize) -> Option<NodeId> {
        self.values[k - 1].as_node()
    }

    /// `$k` as `List *`.
    pub fn list(&self, k: usize) -> ListId {
        self.values[k - 1].as_list()
    }

    /// `$k` as `char *`.
    pub fn str(&self, k: usize) -> Option<StrId> {
        self.values[k - 1].as_str()
    }

    /// `$k` as `int`.
    pub fn int(&self, k: usize) -> i32 {
        self.values[k - 1].as_int()
    }

    /// `$k` as `bool`.
    pub fn boolean(&self, k: usize) -> bool {
        self.values[k - 1].as_bool()
    }

    /// `@k`.
    pub fn loc(&self, k: usize) -> Loc {
        Loc(self.locs[k - 1])
    }
}

/// Run the action of `rule`: `$$` from `rhs`, with `@$ = loc`.
///
/// TODO(M3): forward to the generated dispatcher
/// (`generated::dispatch`), which calls template-generated functions or the
/// hand-written ports registered in [`registry`]. Under
/// `cfg(feature = "coverage")` bump the rule counter first.
pub fn dispatch(rule: u16, cx: &mut Cx, rhs: Rhs<'_>, loc: Loc) -> PgResult<Slot> {
    unimplemented!("M3: action dispatch")
}

/// Where each rule's action comes from.
pub mod registry {
    /// How a rule's action is implemented.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum ActionSource {
        /// No action in gram.y: `$$ = $1` (or unset for an empty rule).
        Default,
        /// Generated from a template by `xtask gen-actions`.
        Template,
        /// Hand-written in `actions::hand`.
        Hand,
    }

    /// One row of the registry.
    #[derive(Clone, Copy, Debug)]
    pub struct ActionInfo {
        /// Bison `--report` spelling: `"lhs: rhs1 rhs2"`, `%empty` for empty.
        pub signature: &'static str,
        /// SHA-256 (hex) of the normalised C action text, from
        /// `actions.manifest`; empty for [`ActionSource::Default`].
        pub c_hash: &'static str,
        /// Line of the action in the pinned gram.y.
        pub gram_line: u32,
        pub source: ActionSource,
    }

    /// The registry for the active grammar, indexed by rule number.
    ///
    /// TODO(M3): generated next to the dispatcher.
    pub fn table() -> &'static [ActionInfo] {
        unimplemented!("M3: action registry")
    }
}
