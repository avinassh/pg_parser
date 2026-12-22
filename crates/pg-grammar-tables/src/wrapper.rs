//! The `Grammar` implementation shared by the version modules.

/// `impl Grammar for $t` over the modules `tables` and `symbols` that the
/// invoking version module declares (`src/pg18.rs`, `src/pg19.rs`): one
/// body for every major, so a new major's module holds declarations only
/// (decision D68).
macro_rules! grammar_impl {
    ($t:ident) => {
        // Conversions use `From` (or none, where the table already has the
        // trait's type), never `as`: if a regenerated table gets a type that does
        // not convert losslessly, this file stops compiling instead of truncating
        // values.
        #[allow(
            clippy::indexing_slicing,
            reason = "the driver's indices stay in bounds on every input (tests/safety.rs); \
                      the trait's docs say who else may pass what"
        )]
        impl crate::Grammar for $t {
            const SOURCE: &'static str = tables::SOURCE;
            const BISON_VERSION: &'static str = tables::BISON_VERSION;
            const GRAM_Y_SHA256: &'static str = tables::GRAM_Y_SHA256;

            const YYFINAL: crate::StateId = tables::YYFINAL;
            const YYLAST: i32 = tables::YYLAST;
            const YYNTOKENS: crate::SymbolKind = tables::YYNTOKENS;
            const YYNNTS: u16 = tables::YYNNTS;
            const YYNRULES: crate::RuleId = tables::YYNRULES;
            const YYNSTATES: u16 = tables::YYNSTATES;
            const YYMAXUTOK: crate::TokenCode = tables::YYMAXUTOK;
            const YYPACT_NINF: i32 = tables::YYPACT_NINF;
            const YYTABLE_NINF: i32 = tables::YYTABLE_NINF;
            // Bison 3.6 and later number YYEOF 0, YYerror 1 and YYUNDEF 2 as symbol
            // kinds; tests/tables.rs checks these against the symbol names.
            const YYUNDEF_KIND: crate::SymbolKind = 2;
            const YYEOF_KIND: crate::SymbolKind = 0;

            #[inline(always)]
            fn translate(code: crate::TokenCode) -> crate::SymbolKind {
                // Bison's YYTRANSLATE: codes above YYMAXUTOK are YYUNDEF.
                match tables::YYTRANSLATE.get(usize::from(code)) {
                    Some(&kind) => crate::SymbolKind::from(kind),
                    None => Self::YYUNDEF_KIND,
                }
            }
            #[inline(always)]
            fn pact(state: crate::StateId) -> i32 {
                tables::YYPACT[usize::from(state)]
            }
            #[inline(always)]
            fn defact(state: crate::StateId) -> crate::RuleId {
                crate::RuleId::from(tables::YYDEFACT[usize::from(state)])
            }
            #[inline(always)]
            fn pgoto(nterm: u16) -> i32 {
                i32::from(tables::YYPGOTO[usize::from(nterm)])
            }
            #[inline(always)]
            fn defgoto(nterm: u16) -> crate::StateId {
                crate::StateId::from(tables::YYDEFGOTO[usize::from(nterm)])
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
            fn r1(rule: crate::RuleId) -> crate::SymbolKind {
                crate::SymbolKind::from(tables::YYR1[usize::from(rule)])
            }
            #[inline(always)]
            fn r2(rule: crate::RuleId) -> u8 {
                tables::YYR2[usize::from(rule)]
            }

            fn symbol_name(kind: crate::SymbolKind) -> &'static str {
                symbols::YYTNAME[usize::from(kind)]
            }
            fn rule_signature(rule: crate::RuleId) -> &'static str {
                symbols::RULE_SIGNATURES[usize::from(rule)]
            }
            fn rule_line(rule: crate::RuleId) -> u32 {
                u32::from(tables::YYRLINE[usize::from(rule)])
            }
        }
    };
}
