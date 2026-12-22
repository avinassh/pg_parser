//! # pg-grammar-tables
//!
//! PostgreSQL's LALR(1) automaton, taken verbatim from GNU Bison 3.8.2 run on
//! the **unmodified** `gram.y` of the pinned PostgreSQL release, and emitted as
//! Rust by our own Bison skeleton (`xtask/skeleton/rust.m4`).
//!
//! Nothing in this crate is derived by hand. That is the central bet of the
//! design (`docs/design.md`, "The prototype already proves the hardest
//! guarantee"): we never re-derive the automaton, so precedence resolution
//! (1,455 shift/reduce conflicts in PG 18), default reductions and error
//! timing are PostgreSQL's by construction.
//!
//! ## What lives here
//!
//! | Item | Source | Status |
//! |---|---|---|
//! | [`Grammar`] | hand-written contract between the tables and the driver; `grammar_impl!` (`src/wrapper.rs`) implements it over the generated data of each major | done |
//! | `pg18::Pg18` tables, tokens, symbol names, rule signatures (feature `pg18`, the default) | `cargo xtask gen-grammar --pg 18` into `generated/pg18/` | done; equal to Bison's own C tables (`tests/tables.rs`) |
//! | `pg19::Pg19`, the same for PostgreSQL 19 (feature `pg19`) | `cargo xtask gen-grammar --pg 19` into `generated/pg19/` | done (M7); the same test |
//! | [`active`], [`Active`] | the module and grammar of the one major a build targets | done |
//! | `generated/pgNN/actions.manifest` | same runs; consumed by `xtask gen-actions` and the action-hash test in `pg-parser` (M3) | done |
//!
//! `tests/safety.rs` checks the build's major's tables for the LR driver
//! of `pg-parser`, on every input: its lookups stay inside the tables, a
//! reduction never pops more than its right-hand side pushed, the goto it
//! needs exists, and no run of reductions goes on without a shift (the
//! safety check of the validator of Jourdan, Pottier and Leroy, and a check
//! that the driver ends; TODO.md item 32).
//!
//! Generated files are checked in, so an ordinary `cargo build` never needs
//! Bison. CI regenerates them with the pinned Bison and fails on any diff
//! (`cargo xtask check-fresh`). **Never edit a generated file**; change the
//! generator or the pin and regenerate.
//!
//! ## Table semantics (Bison 3.8.2, `bison.m4` `b4_integral_parser_tables_map`)
//!
//! * `pact[state]`: index into `table` of the row for `state`. The sentinel
//!   [`Grammar::YYPACT_NINF`] means "default action only, no lookahead needed";
//!   the driver must not call the lexer in that case.
//! * `defact[state]`: default reduction rule for `state`; `0` means error.
//! * `pgoto[nterm]` / `defgoto[nterm]`: the goto table, row-displaced exactly
//!   like the action table.
//! * `table[pact[state] + kind]`: positive = shift to that state, negative =
//!   reduce by rule `-n`, [`Grammar::YYTABLE_NINF`] = explicit syntax error
//!   (63 entries in PG 18, all from `%nonassoc`).
//! * `check[i]`: validates every lookup; the entry is valid only if
//!   `check[i] == kind` (actions) or `== state` (gotos).
//! * `r1[rule]`: left-hand-side symbol kind. `r2[rule]`: right-hand-side length
//!   (max 21 in PG 18).
//! * `translate[code]`: external token code (what the lexer returns, `gram.h`
//!   numbering) to internal symbol kind. Codes above `YYMAXUTOK` map to
//!   `YYUNDEF`.
//!
//! The generator gives each table the narrowest integer type that holds its
//! values (`pact` is `i32` because its maximum is 123,318; `table`/`check` are
//! `i16`). Widening everything to `i32` cost about 20% in the prototype.
//!
//! ## Numbering vocabulary
//!
//! * [`TokenCode`]: external token number as in `gram.h` (0 = end of input,
//!   1..=255 = single-byte tokens such as `'='`, 256 = `error`,
//!   257 = `YYUNDEF`, 258.. = named tokens such as `IDENT`).
//! * [`SymbolKind`]: Bison's internal symbol number (terminals first, then
//!   nonterminals). Never mix the two: always go through [`Grammar::translate`].
//! * [`StateId`], [`RuleId`]: automaton state and rule numbers, numbered as
//!   in Bison's C tables (decision D16). Rule numbers are **not stable across
//!   PostgreSQL versions**; key anything long-lived by
//!   [`Grammar::rule_signature`] instead.

// Rule 6: no panic on any input. Outside tests the constructs that can
// panic are refused, and each one that stays says why it cannot (decision
// D88); `cargo xtask panics` checks the compiled code as well.
#![cfg_attr(
    not(test),
    deny(
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_used
    )
)]

pub mod grammar;
pub use grammar::{Grammar, RuleId, StateId, SymbolKind, TokenCode};

#[macro_use]
mod wrapper;

#[cfg(feature = "pg18")]
pub mod pg18;
#[cfg(feature = "pg19")]
pub mod pg19;

// Exactly one major per build (decisions D4 and D68). Code that is the
// same for every major names `active` and `Active`, never `pg18`.

/// The major this build targets: its token codes (`active::tok`), its
/// feature name (`active::FEATURE`, as `pins.tsv` spells it) and its
/// number (`active::MAJOR`).
#[cfg(feature = "pg18")]
pub use pg18 as active;
/// The grammar of the major this build targets.
#[cfg(feature = "pg18")]
pub use pg18::Pg18 as Active;

/// The major this build targets: its token codes (`active::tok`), its
/// feature name (`active::FEATURE`, as `pins.tsv` spells it) and its
/// number (`active::MAJOR`).
#[cfg(all(feature = "pg19", not(feature = "pg18")))]
pub use pg19 as active;
/// The grammar of the major this build targets.
#[cfg(all(feature = "pg19", not(feature = "pg18")))]
pub use pg19::Pg19 as Active;

#[cfg(not(any(feature = "pg18", feature = "pg19")))]
compile_error!(
    "enable exactly one PostgreSQL version feature of pg-grammar-tables (`pg18` or `pg19`)"
);
#[cfg(all(feature = "pg18", feature = "pg19"))]
compile_error!(
    "the features `pg18` and `pg19` of pg-grammar-tables are both on; a build targets one \
     major (turn off default features to choose `pg19`)"
);
