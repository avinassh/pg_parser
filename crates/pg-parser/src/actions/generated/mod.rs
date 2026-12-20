//! Output of `cargo xtask gen-actions --pg 18`. **Do not edit.**
//!
//! # PLACEHOLDER(M3)
//!
//! The generator reads `pg-grammar-tables/generated/pg18/actions.manifest`,
//! translates every action it has a template for, and writes:
//!
//! * `pg18/dispatch.rs`: `pub fn dispatch(rule, cx, rhs, loc) -> PgResult<Slot>`,
//!   one `match` arm per action rule, falling back to `$1`;
//! * `pg18/<nonterminal group>.rs`: the translated actions, each with a
//!   `// gram.y L<line>: <C text>` comment and its signature and hash;
//! * `pg18/registry.rs`: the [`super::registry::ActionInfo`] table;
//! * `pg18/UNTRANSLATED.txt`: every action the templates could not handle,
//!   which must each have a hand-written port in `super::hand` with a
//!   matching signature and hash (the generator fails otherwise).
//!
//! Measuring translator coverage (what fraction of the 2,279 actions the
//! templates handle) is the first task of M3.
