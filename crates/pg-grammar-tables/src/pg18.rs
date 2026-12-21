//! PostgreSQL 18 grammar (pin: `REL_18_7`, see `/pins.tsv`).
//!
//! A small hand-written wrapper over the modules that
//! `cargo xtask gen-grammar --pg 18` writes into `generated/pg18/`; the
//! `Grammar` implementation over them is `grammar_impl!` (`wrapper.rs`),
//! shared by every major. Each accessor is one line over a `static` array,
//! so the driver's hot loop compiles to plain loads (bounds checks
//! included; the prototype measured them at no cost).
//!
//! The generated files are modules, not `include!` fragments, because rustc
//! rejects inner attributes such as `#![allow(...)]` in an `include!`d file.
//! `#[rustfmt::skip]` keeps their Bison-like layout: they are compared byte
//! for byte by `cargo xtask check-fresh`, never formatted.

#[rustfmt::skip]
#[path = "../generated/pg18/tables.rs"]
mod tables;

/// External token codes (`gram.h` numbering), e.g. `tok::IDENT`.
///
/// The lexer and the keyword table refer to tokens by these names; nothing
/// else may hard-code a token number. Single-character tokens have no
/// constant: their code is the character (`b'=' as u16`).
#[rustfmt::skip]
#[path = "../generated/pg18/tokens.rs"]
pub mod tok;

#[rustfmt::skip]
#[path = "../generated/pg18/symbols.rs"]
mod symbols;

/// Marker type for the PostgreSQL 18 grammar.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pg18;

/// The Cargo feature of this major, as `pins.tsv` and the paths of
/// vendored and generated files spell it.
pub const FEATURE: &str = "pg18";

/// The PostgreSQL major.
pub const MAJOR: u32 = 18;

grammar_impl!(Pg18);
