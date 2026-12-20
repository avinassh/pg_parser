//! Numeric literals (scan.l L370-L436 definitions, L1010-L1070 rules).
//!
//! The rules, in scan.l order (ties go to the earlier rule):
//!
//! ```text
//! decinteger    {decdigit}(_?{decdigit})*
//! hexinteger    0[xX](_?{hexdigit})+        (also octinteger 0[oO], bininteger 0[bB])
//! hexfail       0[xX]_?                     "invalid hexadecimal integer" (likewise octal, binary)
//! numeric       (({decinteger}\.{decinteger}?)|(\.{decinteger}))
//! numericfail   {decinteger}\.\.            yyless(yyleng-2): integer, then DOT_DOT
//! real          ({decinteger}|{numeric})[Ee][-+]?{decinteger}
//! realfail      ({decinteger}|{numeric})[Ee][-+]      "trailing junk after numeric literal"
//! integer_junk  {decinteger}{identifier}    "trailing junk after numeric literal" (also hex/oct/bin)
//! numeric_junk  {numeric}{identifier}       "
//! real_junk     {real}{identifier}          "
//! ```
//!
//! Rule order matters where lengths tie: `integer_junk` must lose to
//! `hexinteger` on `0x1F` (scan.l comments, L404-L436).

use crate::diag::PgResult;
use crate::lexer::Lexer;
use crate::token::{Sink, Token};

impl Lexer<'_> {
    /// Lex a number starting at `start` (a digit, or `.` followed by a digit).
    ///
    /// TODO(M2): write a small explicit DFA that walks forward once, remembers
    /// the last accepting rule and its end, and picks the longest match with
    /// scan.l rule order as the tie-break. Because scan.l is backup-free, one
    /// forward pass reproduces flex exactly. Verified outputs (golden files):
    ///
    /// | Input | Result |
    /// |---|---|
    /// | `0x_1F` | ICONST 31 |
    /// | `2147483648` | FCONST "2147483648" (soft-error fallback, see below) |
    /// | `1_000.5e3` | FCONST "1_000.5e3" (underscores kept) |
    /// | `1.e5`, `.5`, `1.` | FCONST |
    /// | `1..10` | ICONST 1, DOT_DOT, ICONST 10 |
    /// | `1...2` | ICONST 1, DOT_DOT, FCONST ".2" |
    /// | `0x` | error "invalid hexadecimal integer" |
    /// | `0b2`, `1_`, `1__0`, `1e`, `1ea`, `123abc` | error "trailing junk after numeric literal" |
    ///
    /// Errors are `scanner_yyerror` at the token start with the whole match as
    /// "at or near" text (`123abc` reports `at or near "123abc"`).
    pub(crate) fn lex_number(&mut self, start: usize, sink: &mut Sink<'_>) -> PgResult<Token> {
        unimplemented!("M2: numbers")
    }
}

/// `process_integer_literal`: ICONST if `pg_strtoint32_safe(text)` succeeds,
/// else FCONST holding the **original text**.
///
/// `pg_strtoint32_safe` (numutils.c) handles the `0x`/`0o`/`0b` prefixes and
/// `_` separators itself. Its failure is a *soft* error (ErrorSaveContext),
/// so an out-of-range integer silently becomes FCONST. pgtk's oracle once
/// stubbed this as a hard error and wrongly rejected 131 regression
/// statements (`SELECT 2147483648`); keep `tests/golden` and the parser spec
/// tests for `SELECT 2147483648`, `SELECT -2147483649`, `SELECT 0x100000000`.
pub(crate) fn integer_value(text: &[u8]) -> Option<i32> {
    // TODO(M2): port pg_strtoint32_safe exactly (sign handling is the
    // grammar's job; the scanner only sees unsigned literals).
    unimplemented!("M2: pg_strtoint32_safe")
}
