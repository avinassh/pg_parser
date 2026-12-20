//! PostgreSQL 18 grammar (pin: `REL_18_7`, see `/pins.tsv`).
//!
//! A small hand-written wrapper over the modules that
//! `cargo xtask gen-grammar --pg 18` writes into `generated/pg18/`. Each
//! accessor is one line over a `static` array, so the driver's hot loop
//! compiles to plain loads (bounds checks included; the prototype measured
//! them at no cost).
//!
//! The generated files are modules, not `include!` fragments, because rustc
//! rejects inner attributes such as `#![allow(...)]` in an `include!`d file.
//! `#[rustfmt::skip]` keeps their Bison-like layout: they are compared byte
//! for byte by `cargo xtask check-fresh`, never formatted.

use crate::{Grammar, RuleId, StateId, SymbolKind, TokenCode};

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

// Conversions use `From` (or none, where the table already has the
// trait's type), never `as`: if a regenerated table gets a type that does
// not convert losslessly, this file stops compiling instead of truncating
// values.
impl Grammar for Pg18 {
    const SOURCE: &'static str = tables::SOURCE;
    const BISON_VERSION: &'static str = tables::BISON_VERSION;
    const GRAM_Y_SHA256: &'static str = tables::GRAM_Y_SHA256;

    const YYFINAL: StateId = tables::YYFINAL;
    const YYLAST: i32 = tables::YYLAST;
    const YYNTOKENS: SymbolKind = tables::YYNTOKENS;
    const YYNNTS: u16 = tables::YYNNTS;
    const YYNRULES: RuleId = tables::YYNRULES;
    const YYNSTATES: u16 = tables::YYNSTATES;
    const YYMAXUTOK: TokenCode = tables::YYMAXUTOK;
    const YYPACT_NINF: i32 = tables::YYPACT_NINF;
    const YYTABLE_NINF: i32 = tables::YYTABLE_NINF;
    // Bison 3.6 and later number YYEOF 0, YYerror 1 and YYUNDEF 2 as symbol
    // kinds; tests/pg18_tables.rs checks these against the symbol names.
    const YYUNDEF_KIND: SymbolKind = 2;
    const YYEOF_KIND: SymbolKind = 0;

    #[inline(always)]
    fn translate(code: TokenCode) -> SymbolKind {
        // Bison's YYTRANSLATE: codes above YYMAXUTOK are YYUNDEF.
        match tables::YYTRANSLATE.get(usize::from(code)) {
            Some(&kind) => SymbolKind::from(kind),
            None => Self::YYUNDEF_KIND,
        }
    }
    #[inline(always)]
    fn pact(state: StateId) -> i32 {
        tables::YYPACT[usize::from(state)]
    }
    #[inline(always)]
    fn defact(state: StateId) -> RuleId {
        RuleId::from(tables::YYDEFACT[usize::from(state)])
    }
    #[inline(always)]
    fn pgoto(nterm: u16) -> i32 {
        i32::from(tables::YYPGOTO[usize::from(nterm)])
    }
    #[inline(always)]
    fn defgoto(nterm: u16) -> StateId {
        StateId::from(tables::YYDEFGOTO[usize::from(nterm)])
    }
    #[inline(always)]
    fn table(i: usize) -> i32 {
        i32::from(tables::YYTABLE[i])
    }
    #[inline(always)]
    fn check(i: usize) -> i32 {
        i32::from(tables::YYCHECK[i])
    }
    #[inline(always)]
    fn r1(rule: RuleId) -> SymbolKind {
        SymbolKind::from(tables::YYR1[usize::from(rule)])
    }
    #[inline(always)]
    fn r2(rule: RuleId) -> u8 {
        tables::YYR2[usize::from(rule)]
    }

    fn symbol_name(kind: SymbolKind) -> &'static str {
        symbols::YYTNAME[usize::from(kind)]
    }
    fn rule_signature(rule: RuleId) -> &'static str {
        symbols::RULE_SIGNATURES[usize::from(rule)]
    }
    fn rule_line(rule: RuleId) -> u32 {
        u32::from(tables::YYRLINE[usize::from(rule)])
    }
}
