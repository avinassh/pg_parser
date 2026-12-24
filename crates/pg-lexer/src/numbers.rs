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

use crate::classes::{byte_at, is_ident_start};
use crate::diag::PgResult;
use crate::idents::ident_cont_end;
use crate::lexer::Lexer;
use crate::site::scan_l;
use crate::token::{StrSpan, Token, TokenValue};
use pg_grammar_tables::active::tok;

/// The number rules, in scan.l order: where two match the same length, the
/// smaller one wins (flex's tie-break).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rule {
    Decinteger,
    Hexinteger,
    Octinteger,
    Bininteger,
    Hexfail,
    Octfail,
    Binfail,
    Numeric,
    Numericfail,
    Real,
    Realfail,
    IntegerJunk,
    NumericJunk,
    RealJunk,
}

/// The longest match so far: its end, and the rule that matched it.
struct Longest {
    end: usize,
    rule: Rule,
}

impl Longest {
    /// Offer a match of `rule` ending at `end`.
    fn offer(&mut self, end: usize, rule: Rule) {
        if end > self.end || (end == self.end && rule < self.rule) {
            *self = Longest { end, rule };
        }
    }
}

impl Lexer<'_> {
    /// Lex a number starting at `start` (a digit, or `.` followed by a digit).
    ///
    /// Each rule's longest match from `start` is computed directly, in one
    /// pass over the digits, and the longest wins, ties going to the earlier
    /// rule. The regexes leave little choice:
    ///
    /// ```text
    ///   1_000.5e+3abc
    ///   ^    ^^^^   ^
    ///   |    |||    run of {ident_cont} ends here: the junk rules' end
    ///   |    ||g = end of the exponent's {decinteger}: {real}
    ///   |    |f = end of the fraction's {decinteger}: {numeric}
    ///   |    d = end of the greedy {decinteger}; `.` can only follow it
    ///   start
    /// ```
    ///
    /// * `{decinteger}` (`[0-9](_?[0-9])*`) is greedy: each step takes a
    ///   digit or `_` plus a digit, so the longest match is the only one.
    ///   The same holds for the radix integers' `(_?{hexdigit})+`.
    /// * A `.` can only follow the whole greedy `{decinteger}`, so
    ///   `{numeric}`, `{numericfail}`, `{real}` and `{realfail}` each have
    ///   one candidate.
    /// * `X{identifier}` (the junk rules) matches when some match of `X` is
    ///   followed by an `{ident_start}` byte: the end of `X`'s greedy match,
    ///   or one of its own `_` separators (`1_a` is `1` then `_a`). Since
    ///   digits and `_` are `{ident_cont}`, the identifier then runs to the
    ///   end of the `{ident_cont}` run, whichever split was taken.
    ///
    /// Ties that matter: `0x1F` is both `{hexinteger}` and `{integer_junk}`
    /// (`0` then `x1F`), and the earlier rule wins; `0x` is `{hexfail}`
    /// rather than `{integer_junk}` the same way; `1e5` is `{real}` rather
    /// than `{integer_junk}`. Verified outputs (golden files):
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
    pub(crate) fn lex_number(&mut self, start: usize) -> PgResult<Token> {
        let best = longest_number(self.bytes(), start);
        let end = best.end;
        match best.rule {
            Rule::Decinteger | Rule::Hexinteger | Rule::Octinteger | Rule::Bininteger => {
                Ok(self.process_integer_literal(start, end))
            }
            // "throw back the .., and treat as integer": the match was
            // `{decinteger}..`.
            Rule::Numericfail => Ok(self.process_integer_literal(start, end - 2)),
            Rule::Numeric | Rule::Real => Ok(self.token(
                tok::FCONST,
                start,
                end,
                TokenValue::Str(source_span(start, end)),
            )),
            Rule::Hexfail => {
                Err(self.yyerror(scan_l::L1028, "invalid hexadecimal integer", start, end))
            }
            Rule::Octfail => Err(self.yyerror(scan_l::L1032, "invalid octal integer", start, end)),
            Rule::Binfail => Err(self.yyerror(scan_l::L1036, "invalid binary integer", start, end)),
            Rule::Realfail | Rule::IntegerJunk | Rule::NumericJunk | Rule::RealJunk => {
                let site = match best.rule {
                    Rule::Realfail => scan_l::L1056,
                    Rule::IntegerJunk => scan_l::L1060,
                    Rule::NumericJunk => scan_l::L1064,
                    _ => scan_l::L1068,
                };
                Err(self.yyerror(site, "trailing junk after numeric literal", start, end))
            }
        }
    }

    /// `process_integer_literal` (scan.l L1362-L1376) for `src[start..end]`:
    /// ICONST, or FCONST holding the original text where
    /// `pg_strtoint32_safe` reports a soft error.
    fn process_integer_literal(&mut self, start: usize, end: usize) -> Token {
        let text = self.bytes().get(start..end).unwrap_or_default();
        match integer_value(text) {
            Some(val) => self.token(tok::ICONST, start, end, TokenValue::Int(val)),
            None => self.token(
                tok::FCONST,
                start,
                end,
                TokenValue::Str(source_span(start, end)),
            ),
        }
    }
}

/// The rule that flex picks for the number at `start` (a digit, or `.`
/// followed by a digit), and where its match ends: the longest match of
/// the number rules, the earliest of them on a tie. [`Lexer::lex_number`]
/// says why one pass over the digits finds it.
fn longest_number(s: &[u8], start: usize) -> Longest {
    let first = byte_at(s, start);
    let mut best = Longest {
        end: start,
        rule: Rule::RealJunk,
    };
    // Where `[Ee]` would have to be for {real}: after the {decinteger}, or
    // after the {numeric} if there is one.
    let exponent;
    if first.is_ascii_digit() {
        let d = decinteger_end(s, start);
        best.offer(d, Rule::Decinteger);
        if first == b'0' {
            offer_radix_integer(s, start, &mut best);
        }
        if let Some(e) = junk_end(s, start, d) {
            best.offer(e, Rule::IntegerJunk);
        }
        if byte_at(s, d) == b'.' {
            // {numeric}: `{decinteger}\.{decinteger}?`
            let f = if byte_at(s, d + 1).is_ascii_digit() {
                decinteger_end(s, d + 1)
            } else {
                d + 1
            };
            best.offer(f, Rule::Numeric);
            if byte_at(s, d + 1) == b'.' {
                best.offer(d + 2, Rule::Numericfail);
            }
            if let Some(e) = junk_end(s, d + 1, f) {
                best.offer(e, Rule::NumericJunk);
            }
            exponent = f;
        } else {
            exponent = d;
        }
    } else {
        // {numeric}: `\.{decinteger}`; the caller saw the digit.
        let f = decinteger_end(s, start + 1);
        best.offer(f, Rule::Numeric);
        if let Some(e) = junk_end(s, start + 1, f) {
            best.offer(e, Rule::NumericJunk);
        }
        exponent = f;
    }
    if matches!(byte_at(s, exponent), b'e' | b'E') {
        let signed = matches!(byte_at(s, exponent + 1), b'+' | b'-');
        let x = if signed { exponent + 2 } else { exponent + 1 };
        if byte_at(s, x).is_ascii_digit() {
            let g = decinteger_end(s, x);
            best.offer(g, Rule::Real);
            if let Some(e) = junk_end(s, x, g) {
                best.offer(e, Rule::RealJunk);
            }
        }
        if signed {
            best.offer(exponent + 2, Rule::Realfail);
        }
    }
    best
}

/// `{hexinteger}`, `{octinteger}`, `{bininteger}` and their `fail`
/// rules at a `0` (scan.l L386-L393).
fn offer_radix_integer(s: &[u8], start: usize, best: &mut Longest) {
    let (base, integer, fail) = match byte_at(s, start + 1) {
        b'x' | b'X' => (16, Rule::Hexinteger, Rule::Hexfail),
        b'o' | b'O' => (8, Rule::Octinteger, Rule::Octfail),
        b'b' | b'B' => (2, Rule::Bininteger, Rule::Binfail),
        _ => return,
    };
    // `0[xX](_?{hexdigit})+`
    let end = radix_digits_end(s, start + 2, base);
    if end > start + 2 {
        best.offer(end, integer);
    }
    // `0[xX]_?`
    let fail_end = if byte_at(s, start + 2) == b'_' {
        start + 3
    } else {
        start + 2
    };
    best.offer(fail_end, fail);
}

/// End of the longest `(_?{hexdigit})*` at `start`, or of its like with
/// the digits of another `base`.
fn radix_digits_end(s: &[u8], start: usize, base: u32) -> usize {
    let mut end = start;
    loop {
        if digit_value(byte_at(s, end), base).is_some() {
            end += 1;
        } else if byte_at(s, end) == b'_' && digit_value(byte_at(s, end + 1), base).is_some() {
            end += 2;
        } else {
            return end;
        }
    }
}

/// End of the longest `{decinteger}` (`{decdigit}(_?{decdigit})*`) at
/// `start`, which holds a digit.
fn decinteger_end(s: &[u8], start: usize) -> usize {
    let mut end = start + 1;
    loop {
        if byte_at(s, end).is_ascii_digit() {
            end += 1;
        } else if byte_at(s, end) == b'_' && byte_at(s, end + 1).is_ascii_digit() {
            end += 2;
        } else {
            return end;
        }
    }
}

/// End of `X{identifier}`, where `s[from..to]` is the greedy match of
/// `X`'s last `{decinteger}` (empty for `{numeric}`'s missing
/// fraction), or `None` if no identifier can follow.
///
/// An identifier can start at `to` (an `{ident_start}` byte), or at any
/// `_` separator inside, since the digits before it are a match of
/// `{decinteger}` too. Either way it extends to the end of the
/// `{ident_cont}` run.
fn junk_end(s: &[u8], from: usize, to: usize) -> Option<usize> {
    if !is_ident_start(byte_at(s, to)) && !has_separator(s, from, to) {
        return None;
    }
    Some(ident_cont_end(s, to))
}

/// Whether `s[from..to]` has a `_`.
fn has_separator(s: &[u8], from: usize, to: usize) -> bool {
    let mut i = from;
    while i < to {
        if byte_at(s, i) == b'_' {
            return true;
        }
        i += 1;
    }
    false
}

/// The token value `pstrdup(yytext)` for the match `src[start..end]`.
fn source_span(start: usize, end: usize) -> StrSpan {
    StrSpan::Source {
        start: start as u32,
        len: (end - start) as u32,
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
    let mut ptr = 0;
    // The fast path (L404-L451) accepts plain decimal digits and agrees with
    // the slow path on everything it accepts, so only the slow path
    // (L453-L601) is ported.
    while c_isspace(byte_at(text, ptr)) {
        ptr += 1;
    }
    let mut neg = false;
    if byte_at(text, ptr) == b'-' {
        ptr += 1;
        neg = true;
    } else if byte_at(text, ptr) == b'+' {
        ptr += 1;
    }

    // The base, and `-(PG_INT32_MIN / base)`.
    let (base, limit) = if byte_at(text, ptr) == b'0' {
        match byte_at(text, ptr + 1) {
            b'x' | b'X' => (16, 134_217_728),
            b'o' | b'O' => (8, 268_435_456),
            b'b' | b'B' => (2, 1_073_741_824),
            _ => (10, 214_748_364),
        }
    } else {
        (10, 214_748_364)
    };
    if base != 10 {
        ptr += 2;
    }
    let firstdigit = ptr;
    let (tmp, mut ptr) = accumulate(text, firstdigit, base, limit)?;
    // "require at least one digit"
    if ptr == firstdigit {
        return None;
    }
    // "allow trailing whitespace, but not other trailing chars"
    while c_isspace(byte_at(text, ptr)) {
        ptr += 1;
    }
    if byte_at(text, ptr) != 0 {
        return None;
    }
    if neg {
        // pg_neg_u32_overflow
        if tmp > 1 << 31 {
            return None;
        }
        return Some((-i64::from(tmp)) as i32);
    }
    if tmp > i32::MAX as u32 {
        return None; // out_of_range
    }
    Some(tmp as i32)
}

/// The digit loop of `pg_strtoint32_safe` (numutils.c L479-L578, one copy
/// per base) from `firstdigit`: the value, which may be past `i32::MAX`,
/// and where the digits end; `None` for its soft errors. `limit` is
/// `-(PG_INT32_MIN / base)`: a value past it overflows on the next digit.
fn accumulate(text: &[u8], firstdigit: usize, base: u32, limit: u32) -> Option<(u32, usize)> {
    let mut tmp: u32 = 0;
    let mut ptr = firstdigit;
    loop {
        if let Some(d) = digit_value(byte_at(text, ptr), base) {
            if tmp > limit {
                return None; // out_of_range
            }
            tmp = tmp.wrapping_mul(base).wrapping_add(d);
            ptr += 1;
        } else if byte_at(text, ptr) == b'_' {
            // Decimal: "underscore may not be first".
            if base == 10 && ptr == firstdigit {
                return None; // invalid_syntax
            }
            // "and it must be followed by more digits"; else
            // invalid_syntax
            ptr += 1;
            digit_value(byte_at(text, ptr), base)?;
        } else {
            return Some((tmp, ptr));
        }
    }
}

/// C's `isspace()` in the C locale, which scanner input never reaches.
fn c_isspace(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

/// The value of `b` as a digit of `base`, which is 2, 8, 10 or 16, if it
/// is one.
pub(crate) fn digit_value(b: u8, base: u32) -> Option<u32> {
    let value = match b {
        b'0'..=b'9' => u32::from(b - b'0'),
        b'a'..=b'f' => u32::from(b - b'a') + 10,
        b'A'..=b'F' => u32::from(b - b'A') + 10,
        _ => return None,
    };
    if value < base { Some(value) } else { None }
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
