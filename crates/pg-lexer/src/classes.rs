//! Character classes from scan.l's definitions section (L208-L368).
//!
//! flex runs in `8bit` mode, so these are **byte** classes. Every byte >= 0x80
//! is an identifier byte: U+00A0 (non-breaking space) is part of an
//! identifier, not whitespace.
//!
//! One 256-entry table of bit flags, built at compile time, answers every
//! class question with a load and a mask, so the hot loops inline (the shape
//! oxc and rustc_lexer use; docs/research/lexer_and_filter.md, Q4).

/// `space [ \t\n\r\f\v]`.
const SPACE: u8 = 1 << 0;
/// `newline [\n\r]`.
const NEWLINE: u8 = 1 << 1;
/// `ident_start [A-Za-z\200-\377_]`, which is also `dolq_start`.
const IDENT_START: u8 = 1 << 2;
/// `ident_cont [A-Za-z\200-\377_0-9\$]`.
const IDENT_CONT: u8 = 1 << 3;
/// `dolq_cont [A-Za-z\200-\377_0-9]`.
const DOLQ_CONT: u8 = 1 << 4;
/// `self [,()\[\].;\:\+\-\*\/\%\^\<\>\=]`.
const SELF: u8 = 1 << 5;
/// ``op_chars [\~\!\@\#\^\&\|\`\?\+\-\*\/\%\<\>\=]``.
const OP_CHAR: u8 = 1 << 6;

static CLASS: [u8; 256] = build();

#[allow(
    clippy::indexing_slicing,
    reason = "runs only at compile time, for `CLASS`: an index past the table fails the build"
)]
const fn build() -> [u8; 256] {
    let mut t = [0u8; 256];
    let mut b = 0;
    while b < 256 {
        t[b] = flags(b as u8);
        b += 1;
    }
    t
}

/// The classes that `c` is in.
const fn flags(c: u8) -> u8 {
    let mut f = 0;
    if matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0c | 0x0b) {
        f |= SPACE;
    }
    if matches!(c, b'\n' | b'\r') {
        f |= NEWLINE;
    }
    if c.is_ascii_alphabetic() || c >= 0x80 || c == b'_' {
        f |= IDENT_START | IDENT_CONT | DOLQ_CONT;
    }
    if c.is_ascii_digit() {
        f |= IDENT_CONT | DOLQ_CONT;
    }
    if c == b'$' {
        f |= IDENT_CONT;
    }
    if matches!(
        c,
        b',' | b'('
            | b')'
            | b'['
            | b']'
            | b'.'
            | b';'
            | b':'
            | b'+'
            | b'-'
            | b'*'
            | b'/'
            | b'%'
            | b'^'
            | b'<'
            | b'>'
            | b'='
    ) {
        f |= SELF;
    }
    if matches!(
        c,
        b'~' | b'!'
            | b'@'
            | b'#'
            | b'^'
            | b'&'
            | b'|'
            | b'`'
            | b'?'
            | b'+'
            | b'-'
            | b'*'
            | b'/'
            | b'%'
            | b'<'
            | b'>'
            | b'='
    ) {
        f |= OP_CHAR;
    }
    f
}

/// Byte `i` of `s`, or 0 past its end. The scanner's input has no NUL after
/// truncation (decision D6), so there 0 marks the end and nothing else, as
/// it does for flex.
#[inline(always)]
pub(crate) fn byte_at(s: &[u8], i: usize) -> u8 {
    s.get(i).copied().unwrap_or(0)
}

#[inline(always)]
fn has(b: u8, flag: u8) -> bool {
    // Every `u8` indexes the table, so the fallback is never taken and the
    // compiler drops the check.
    CLASS.get(usize::from(b)).copied().unwrap_or(0) & flag != 0
}

/// `space [ \t\n\r\f\v]` (scan.l L208). `\v` counts since PostgreSQL 17.
/// `scanner_isspace` in scansup.c L117-L128 must agree.
#[inline]
pub(crate) fn is_space(b: u8) -> bool {
    has(b, SPACE)
}

/// `newline [\n\r]` (scan.l L210).
#[inline]
pub(crate) fn is_newline(b: u8) -> bool {
    has(b, NEWLINE)
}

/// `non_newline_space [ \t\f\v]` (scan.l L209).
#[inline]
pub(crate) fn is_non_newline_space(b: u8) -> bool {
    has(b, SPACE) && !has(b, NEWLINE)
}

/// `ident_start [A-Za-z\200-\377_]` (scan.l L332).
#[inline]
pub(crate) fn is_ident_start(b: u8) -> bool {
    has(b, IDENT_START)
}

/// `ident_cont [A-Za-z\200-\377_0-9\$]` (scan.l L333).
#[inline]
pub(crate) fn is_ident_cont(b: u8) -> bool {
    has(b, IDENT_CONT)
}

/// `dolq_start [A-Za-z\200-\377_]` (scan.l L285), the same set as
/// `ident_start`.
#[inline]
pub(crate) fn is_dolq_start(b: u8) -> bool {
    has(b, IDENT_START)
}

/// `dolq_cont [A-Za-z\200-\377_0-9]` (scan.l L286): unlike `ident_cont`,
/// no `$`.
#[inline]
pub(crate) fn is_dolq_cont(b: u8) -> bool {
    has(b, DOLQ_CONT)
}

/// `self [,()\[\].;\:\+\-\*\/\%\^\<\>\=]` (scan.l L366): returned as the
/// byte itself when it stands alone.
#[inline]
pub(crate) fn is_self(b: u8) -> bool {
    has(b, SELF)
}

/// ``op_chars [\~\!\@\#\^\&\|\`\?\+\-\*\/\%\<\>\=]`` (scan.l L367).
#[inline]
pub(crate) fn is_op_char(b: u8) -> bool {
    has(b, OP_CHAR)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each class, spelled out as in scan.l, against the table for all 256
    /// bytes.
    #[test]
    fn classes_match_scan_l() {
        fn set(s: &'static [u8]) -> impl Fn(u8) -> bool {
            move |b| s.contains(&b)
        }
        let space = set(b" \t\n\r\x0c\x0b");
        let newline = set(b"\n\r");
        let letter = |b: u8| b.is_ascii_alphabetic() || b >= 0x80 || b == b'_';
        let self_ = set(b",()[].;:+-*/%^<>=");
        let op = set(b"~!@#^&|`?+-*/%<>=");
        for b in 0..=255u8 {
            assert_eq!(is_space(b), space(b), "{b:#04x}");
            assert_eq!(is_newline(b), newline(b), "{b:#04x}");
            assert_eq!(is_non_newline_space(b), space(b) && !newline(b));
            assert_eq!(is_ident_start(b), letter(b), "{b:#04x}");
            assert_eq!(is_dolq_start(b), letter(b), "{b:#04x}");
            assert_eq!(
                is_ident_cont(b),
                letter(b) || b.is_ascii_digit() || b == b'$',
                "{b:#04x}"
            );
            assert_eq!(is_dolq_cont(b), letter(b) || b.is_ascii_digit(), "{b:#04x}");
            assert_eq!(is_self(b), self_(b), "{b:#04x}");
            assert_eq!(is_op_char(b), op(b), "{b:#04x}");
        }
    }

    #[test]
    fn high_bytes_are_identifier_bytes_not_space() {
        // U+00A0 NO-BREAK SPACE is C2 A0 in UTF-8.
        for b in "\u{a0}".bytes() {
            assert!(is_ident_start(b) && !is_space(b));
        }
        // Vertical tab and form feed are spaces, but not newlines.
        assert!(is_non_newline_space(0x0b) && is_non_newline_space(0x0c));
    }
}
