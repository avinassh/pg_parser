//! The contract between generated grammar modules and the LR driver.
//!
//! The driver in `pg-parser` is written against this trait, so it can be
//! implemented and reviewed before any table is generated, and a second
//! PostgreSQL major (M7) plugs in by generating another implementation.
//! The driver is generic over `G: Grammar`, which keeps the hot loop
//! monomorphic: every accessor below must be `#[inline(always)]` over a
//! `static` array in the implementation.

/// External token code, numbered as in PostgreSQL's generated `gram.h`.
pub type TokenCode = u16;
/// Internal Bison symbol number: `0..YYNTOKENS` are terminals, the rest nonterminals.
pub type SymbolKind = u16;
/// LALR(1) automaton state.
pub type StateId = u16;
/// Grammar rule number, as in the `yyr1`, `yyr2` and `yydefact` tables and the
/// `case N:` labels of Bison's C output (decision D16): rule 0 is an unused
/// placeholder (`r1` and `r2` are 0), rule 1 is Bison's
/// `$accept: parse_toplevel $end`, and rules `2..=YYNRULES` are gram.y's
/// productions in file order. Bison's `--report` output numbers the same rules
/// from 0, so report rule `k` is `RuleId` `k + 1`.
pub type RuleId = u16;

/// One PostgreSQL grammar, as emitted by `cargo xtask gen-grammar`.
///
/// Constants mirror the `#define`s of the same names in Bison's `yacc.c`
/// output; accessors mirror the `yy*` arrays (see the crate docs for their
/// meaning). An implementation is a thin hand-written wrapper over generated
/// tables, as `pg18.rs` is over `generated/pg18/`; never hand-write the
/// tables themselves.
///
/// # Panics
///
/// The accessors index their tables, so an argument outside a table
/// panics, as a slice index does: a state, rule or symbol kind the
/// tables do not have, or an index of `table` or `check` past
/// [`Grammar::YYLAST`]. The LR driver passes none:
/// `pg-grammar-tables/tests/safety.rs` follows every state it can reach,
/// on every input, and checks that each lookup stays inside its table
/// (decision D88; TODO.md item 32).
pub trait Grammar: 'static {
    /// `"<feature> <tag> <commit>"` of the gram.y the tables came from, e.g.
    /// `"pg18 REL_18_7 f5c41f6681c9"`.
    const SOURCE: &'static str;
    /// Bison version string asserted at generation time (`"3.8.2"`).
    const BISON_VERSION: &'static str;
    /// SHA-256 of the gram.y the tables came from (hex).
    const GRAM_Y_SHA256: &'static str;

    /// `YYFINAL`: the accepting state, reached *after* shifting end of input.
    const YYFINAL: StateId;
    /// `YYLAST`: last valid index of `table`/`check`.
    const YYLAST: i32;
    /// `YYNTOKENS`: number of terminal symbol kinds.
    const YYNTOKENS: SymbolKind;
    /// `YYNNTS`: number of nonterminals.
    const YYNNTS: u16;
    /// `YYNRULES`: number of rules, counting Bison's `$accept` rule. Valid rule
    /// numbers are `1..=YYNRULES` ([`RuleId`]).
    const YYNRULES: RuleId;
    /// `YYNSTATES`: number of states.
    const YYNSTATES: u16;
    /// `YYMAXUTOK`: largest external token code.
    const YYMAXUTOK: TokenCode;
    /// `YYPACT_NINF`: "default action only" marker in `pact`.
    const YYPACT_NINF: i32;
    /// `YYTABLE_NINF`: "explicit error" marker in `table`.
    const YYTABLE_NINF: i32;
    /// Symbol kind of `YYUNDEF` (what out-of-range token codes translate to).
    const YYUNDEF_KIND: SymbolKind;
    /// Symbol kind of end of input (`YYEOF`, external code 0).
    const YYEOF_KIND: SymbolKind;

    /// `yytranslate`: external token code to symbol kind (`> YYMAXUTOK` gives [`Self::YYUNDEF_KIND`]).
    fn translate(code: TokenCode) -> SymbolKind;
    /// `yypact`.
    fn pact(state: StateId) -> i32;
    /// `yydefact` (0 = error).
    fn defact(state: StateId) -> RuleId;
    /// `yypgoto`, indexed by `lhs_kind - YYNTOKENS`.
    fn pgoto(nterm: u16) -> i32;
    /// `yydefgoto`, indexed by `lhs_kind - YYNTOKENS`.
    fn defgoto(nterm: u16) -> StateId;
    /// `yytable`; callers guarantee `0 <= i <= YYLAST`.
    fn table(i: usize) -> i32;
    /// `yycheck`; callers guarantee `0 <= i <= YYLAST`.
    fn check(i: usize) -> i32;
    /// `yyr1`: left-hand-side symbol kind of `rule` (0 for the unused rule 0).
    fn r1(rule: RuleId) -> SymbolKind;
    /// `yyr2`: right-hand-side length of `rule` (0 for the unused rule 0).
    fn r2(rule: RuleId) -> u8;

    /// `yytname`: Bison's name for a symbol kind (`"IDENT"`, `"'='"`, `"a_expr"`).
    fn symbol_name(kind: SymbolKind) -> &'static str;
    /// Stable rule key `"lhs: rhs1 rhs2 ..."`, built from Bison's
    /// `b4_rhs`/`b4_prhs` muscles and spelled as in the Grammar section of
    /// Bison's `--report` output (`$end`, `%empty` for an empty right-hand
    /// side, `'='` for character tokens). Used to key hand-ported actions
    /// across PostgreSQL versions. Rule 0 has the empty signature `""`.
    fn rule_signature(rule: RuleId) -> &'static str;
    /// `yyrline`: gram.y line of `rule`, for diagnostics and coverage reports.
    fn rule_line(rule: RuleId) -> u32;

    /// Name used in token dumps for an external code: `EOF` for 0, `'c'` for
    /// printable single-byte tokens and `'\xNN'` for other bytes, the gram.y
    /// token name for named tokens (`IDENT`, `NOT_LA`), and `?` for codes no
    /// named token has (256 `YYerror`, 257 `YYUNDEF`, anything above
    /// `YYMAXUTOK`).
    ///
    /// This is byte for byte what `spike/probe/lexdump.c` prints, whose output
    /// is the golden data in `crates/pg-lexer/tests/golden/`. Provided
    /// method: built on [`Self::translate`] and [`Self::symbol_name`].
    fn token_name(code: TokenCode) -> std::borrow::Cow<'static, str> {
        use std::borrow::Cow;
        match code {
            0 => Cow::Borrowed("EOF"),
            // lexdump.c: `t > 0x20 && t < 0x7f` prints '%c', other bytes '\x%02x'.
            0x21..=0x7e => Cow::Owned(format!("'{}'", char::from(code as u8))),
            1..=0xff => Cow::Owned(format!("'\\x{code:02x}'")),
            _ => {
                let kind = Self::translate(code);
                // Named tokens start at 258; their yytname is their gram.h name.
                if code >= 258 && kind != Self::YYUNDEF_KIND {
                    Cow::Borrowed(Self::symbol_name(kind))
                } else {
                    Cow::Borrowed("?")
                }
            }
        }
    }
}
