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

/// `pg_strtoint32_safe(text, escontext)` (numutils.c L389-L611): the value
/// of an integer literal, or `None` where the C reports a soft error
/// ("out of range" or "invalid input syntax"), which
/// `process_integer_literal` (scan.l L1362-L1376) turns into FCONST holding
/// the **original text**.
///
/// The end of `text` plays the C string's terminating NUL. The scanner only
/// passes `{decinteger}`, `{hexinteger}`, `{octinteger}`, `{bininteger}` and
/// `{param}` digits, but the port keeps every branch of the C: leading and
/// trailing `isspace`, a sign, the `0x`/`0o`/`0b` prefixes and `_`
/// separators.
///
/// pgtk's oracle once stubbed the soft error as a hard one and wrongly
/// rejected 131 regression statements (`SELECT 2147483648`); the golden
/// files hold `2147483648` and `0x100000000` as FCONST.
pub(crate) fn integer_value(text: &[u8]) -> Option<i32> {
    const MIN_DIV: [u32; 4] = [
        // -(PG_INT32_MIN / base) for base 10, 16, 8, 2
        214_748_364,
        134_217_728,
        268_435_456,
        1_073_741_824,
    ];
    let at = |i: usize| text.get(i).copied().unwrap_or(0);
    // C isspace() in the C locale, which scanner input never reaches.
    let isspace = |b: u8| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c);

    // The fast path (L404-L451) accepts plain decimal digits and agrees with
    // the slow path on everything it accepts, so only the slow path
    // (L453-L601) is ported.
    let mut ptr = 0;
    while isspace(at(ptr)) {
        ptr += 1;
    }
    let mut neg = false;
    if at(ptr) == b'-' {
        ptr += 1;
        neg = true;
    } else if at(ptr) == b'+' {
        ptr += 1;
    }

    let (base, limit, digit): (u32, u32, fn(u8) -> Option<u32>) = match (at(ptr), at(ptr + 1)) {
        (b'0', b'x' | b'X') => (16, MIN_DIV[1], |b| (b as char).to_digit(16)),
        (b'0', b'o' | b'O') => (8, MIN_DIV[2], |b| (b as char).to_digit(8)),
        (b'0', b'b' | b'B') => (2, MIN_DIV[3], |b| (b as char).to_digit(2)),
        _ => (10, MIN_DIV[0], |b| (b as char).to_digit(10)),
    };
    if base != 10 {
        ptr += 2;
    }
    let firstdigit = ptr;
    let mut tmp: u32 = 0;
    loop {
        if let Some(d) = digit(at(ptr)) {
            if tmp > limit {
                return None; // out_of_range
            }
            tmp = tmp.wrapping_mul(base).wrapping_add(d);
            ptr += 1;
        } else if at(ptr) == b'_' {
            // Decimal: "underscore may not be first".
            if base == 10 && ptr == firstdigit {
                return None; // invalid_syntax
            }
            // "and it must be followed by more digits"
            ptr += 1;
            digit(at(ptr))?;
        } else {
            break;
        }
    }
    // "require at least one digit"
    if ptr == firstdigit {
        return None;
    }
    // "allow trailing whitespace, but not other trailing chars"
    while isspace(at(ptr)) {
        ptr += 1;
    }
    if at(ptr) != 0 {
        return None;
    }
    if neg {
        // pg_neg_u32_overflow
        if tmp > 1 << 31 {
            return None;
        }
        return Some((-i64::from(tmp)) as i32);
    }
    i32::try_from(tmp).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_values() {
        for (text, value) in [
            ("0", Some(0)),
            ("42", Some(42)),
            ("007", Some(7)),
            ("2147483647", Some(i32::MAX)),
            // One past INT32_MAX: FCONST in the golden files.
            ("2147483648", None),
            ("99999999999", None),
            ("1_000_000", Some(1_000_000)),
            ("0x1F", Some(31)),
            ("0X1f", Some(31)),
            // The golden file's `0x_1F`: after a prefix an underscore may
            // come first.
            ("0x_1F", Some(31)),
            ("0x7FFFFFFF", Some(i32::MAX)),
            ("0x80000000", None),
            ("0x100000000", None),
            ("0o17", Some(15)),
            ("0O777", Some(511)),
            ("0o_7", Some(7)),
            ("0b101", Some(5)),
            ("0B1_1", Some(3)),
            ("0b1111111111111111111111111111111", Some(i32::MAX)),
            ("0b10000000000000000000000000000000", None),
            // Shapes the scanner never passes, but the C handles.
            ("", None),
            ("_1", None),
            ("1_", None),
            ("1__0", None),
            ("0x", None),
            ("0x_", None),
            ("1a", None),
            (" 12 ", Some(12)),
            ("+5", Some(5)),
            ("-5", Some(-5)),
            ("-2147483648", Some(i32::MIN)),
            ("-2147483649", None),
            ("-0x80000000", Some(i32::MIN)),
        ] {
            assert_eq!(integer_value(text.as_bytes()), value, "{text:?}");
        }
    }

    /// The overflow check runs before each multiplication, as in the C, so a
    /// value never wraps on the way to INT32_MAX + 1.
    #[test]
    fn overflow_is_caught_before_wrapping() {
        assert_eq!(integer_value(b"4294967296"), None);
        assert_eq!(integer_value(b"42949672950"), None);
        assert_eq!(integer_value(b"0xFFFFFFFFF"), None);
    }
}
