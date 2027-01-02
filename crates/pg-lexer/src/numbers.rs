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

use crate::classes::{is_ident_cont, is_ident_start};
use crate::diag::PgResult;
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
        let at = |i: usize| self.byte(i);
        let mut best = Longest {
            end: start,
            rule: Rule::RealJunk,
        };
        // Where `[Ee]` would have to be for {real}, and the stretch of
        // {decinteger} digits before it whose separators can start junk.
        let exponent_base;
        if at(start).is_ascii_digit() {
            let d = self.decinteger_end(start);
            best.offer(d, Rule::Decinteger);
            if at(start) == b'0' {
                self.offer_radix_integer(start, &mut best);
            }
            if let Some(e) = self.junk_end(start, d) {
                best.offer(e, Rule::IntegerJunk);
            }
            if at(d) == b'.' {
                // {numeric}: `{decinteger}\.{decinteger}?`
                let f = if at(d + 1).is_ascii_digit() {
                    self.decinteger_end(d + 1)
                } else {
                    d + 1
                };
                best.offer(f, Rule::Numeric);
                if at(d + 1) == b'.' {
                    best.offer(d + 2, Rule::Numericfail);
                }
                if let Some(e) = self.junk_end(d + 1, f) {
                    best.offer(e, Rule::NumericJunk);
                }
                exponent_base = f;
            } else {
                exponent_base = d;
            }
        } else {
            // {numeric}: `\.{decinteger}`; the caller saw the digit.
            let f = self.decinteger_end(start + 1);
            best.offer(f, Rule::Numeric);
            if let Some(e) = self.junk_end(start + 1, f) {
                best.offer(e, Rule::NumericJunk);
            }
            exponent_base = f;
        }
        let b = exponent_base;
        if matches!(at(b), b'e' | b'E') {
            let signed = matches!(at(b + 1), b'+' | b'-');
            let x = b + 1 + usize::from(signed);
            if at(x).is_ascii_digit() {
                let g = self.decinteger_end(x);
                best.offer(g, Rule::Real);
                if let Some(e) = self.junk_end(x, g) {
                    best.offer(e, Rule::RealJunk);
                }
            }
            if signed {
                best.offer(b + 2, Rule::Realfail);
            }
        }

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

    /// `{hexinteger}`, `{octinteger}`, `{bininteger}` and their `fail`
    /// rules at a `0` (scan.l L386-L393).
    fn offer_radix_integer(&self, start: usize, best: &mut Longest) {
        let (digit, integer, fail): (fn(u8) -> bool, Rule, Rule) = match self.byte(start + 1) {
            b'x' | b'X' => (
                |b: u8| b.is_ascii_hexdigit(),
                Rule::Hexinteger,
                Rule::Hexfail,
            ),
            b'o' | b'O' => (
                |b: u8| matches!(b, b'0'..=b'7'),
                Rule::Octinteger,
                Rule::Octfail,
            ),
            b'b' | b'B' => (
                |b: u8| matches!(b, b'0' | b'1'),
                Rule::Bininteger,
                Rule::Binfail,
            ),
            _ => return,
        };
        // `0[xX](_?{hexdigit})+`
        let mut end = start + 2;
        loop {
            if digit(self.byte(end)) {
                end += 1;
            } else if self.byte(end) == b'_' && digit(self.byte(end + 1)) {
                end += 2;
            } else {
                break;
            }
        }
        if end > start + 2 {
            best.offer(end, integer);
        }
        // `0[xX]_?`
        let fail_end = start + 2 + usize::from(self.byte(start + 2) == b'_');
        best.offer(fail_end, fail);
    }

    /// End of the longest `{decinteger}` (`{decdigit}(_?{decdigit})*`) at
    /// `start`, which holds a digit.
    fn decinteger_end(&self, start: usize) -> usize {
        let mut end = start + 1;
        loop {
            if self.byte(end).is_ascii_digit() {
                end += 1;
            } else if self.byte(end) == b'_' && self.byte(end + 1).is_ascii_digit() {
                end += 2;
            } else {
                return end;
            }
        }
    }

    /// End of `X{identifier}`, where `src[from..to]` is the greedy match of
    /// `X`'s last `{decinteger}` (empty for `{numeric}`'s missing
    /// fraction), or `None` if no identifier can follow.
    ///
    /// An identifier can start at `to` (an `{ident_start}` byte), or at any
    /// `_` separator inside, since the digits before it are a match of
    /// `{decinteger}` too. Either way it extends to the end of the
    /// `{ident_cont}` run.
    fn junk_end(&self, from: usize, to: usize) -> Option<usize> {
        let s = self.bytes();
        let separated = s.get(from..to).is_some_and(|run| run.contains(&b'_'));
        if !separated && !is_ident_start(self.byte(to)) {
            return None;
        }
        let mut end = to;
        while is_ident_cont(self.byte(end)) {
            end += 1;
        }
        Some(end)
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

    /// Each rule of trailing junk reports from its own line of scan.l,
    /// the site that `pg-difftest coverage` compares with PostgreSQL's:
    /// {realfail}, {integer_junk}, {numeric_junk} and {real_junk}
    /// (scan.l L1054-L1069).
    #[test]
    fn each_junk_rule_reports_from_its_own_line() {
        for (text, site) in [
            ("1e+", scan_l::L1056),
            ("1a", scan_l::L1060),
            ("1.5a", scan_l::L1064),
            ("1e+5a", scan_l::L1068),
        ] {
            let (mut buf, mut notices) = (Vec::new(), Vec::new());
            let mut sink = crate::token::Sink {
                buf: &mut buf,
                notices: &mut notices,
            };
            let err = Lexer::new(text, crate::config::LexConfig::default())
                .next_token(&mut sink)
                .unwrap_err();
            assert_eq!(
                err.message,
                format!("trailing junk after numeric literal at or near \"{text}\""),
            );
            assert_eq!(err.site, site, "{text}");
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
