//! The token layer of node text, ported exactly: `outToken` and `outChar`
//! (outfuncs.c) for writing, and `pg_strtok`, `debackslash` and
//! `nodeTokenType` (read.c) for reading.
//!
//! Everything works on bytes, as the C does. read.c is not vendored; its
//! line numbers below are those of `src/backend/nodes/read.c` at the pin
//! (the oracle's source tree has it).

/// `outToken(str, s)` (outfuncs.c L154-L189): write a string so that
/// `pg_strtok` reads it back as one token.
///
/// * `None` (C `NULL`) is `<>`; the empty string is `""`.
/// * A backslash goes before the first byte if it is `<`, `"`, a digit, or
///   `+`/`-` followed by a digit or `.`.
/// * A backslash goes before every space, newline, tab, `(`, `)`, `{`, `}`
///   and `\`.
///
/// Other bytes, including UTF-8 sequences, are copied unchanged (C's
/// `isdigit` on an `unsigned char` is ASCII only). A C string ends at its
/// first NUL, so the copy stops there too.
pub fn out_token(out: &mut Vec<u8>, s: Option<&[u8]>) {
    let Some(s) = s else {
        out.extend_from_slice(b"<>");
        return;
    };
    let s = s.split(|&b| b == 0).next().unwrap_or_default();
    let Some(&first) = s.first() else {
        out.extend_from_slice(b"\"\"");
        return;
    };
    let second = s.get(1).copied().unwrap_or(0);
    if first == b'<'
        || first == b'"'
        || first.is_ascii_digit()
        || ((first == b'+' || first == b'-') && (second.is_ascii_digit() || second == b'.'))
    {
        out.push(b'\\');
    }
    for &b in s {
        if matches!(b, b' ' | b'\n' | b'\t' | b'(' | b')' | b'{' | b'}' | b'\\') {
            out.push(b'\\');
        }
        out.push(b);
    }
}

/// `outChar(str, c)` (outfuncs.c L195-L211): NUL is `<>`, any other byte
/// is [`out_token`] of the one-byte string.
pub fn out_char(out: &mut Vec<u8>, c: u8) {
    if c == 0 {
        out.extend_from_slice(b"<>");
    } else {
        out_token(out, Some(&[c]));
    }
}

/// One token, as `pg_strtok` returns it: its bytes still hold their
/// protective backslashes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Token<'a> {
    /// Byte offset in the text.
    pub start: usize,
    pub bytes: &'a [u8],
}

impl Token<'_> {
    /// `<>` without a backslash: `pg_strtok`'s zero-length token, C's NULL.
    pub fn is_null(&self) -> bool {
        self.bytes == b"<>"
    }

    pub fn is(&self, s: &str) -> bool {
        self.bytes == s.as_bytes()
    }

    /// The token for messages, shortened if long.
    pub fn show(&self) -> String {
        show(self.bytes)
    }
}

/// `bytes` for a message: lossy UTF-8, at most about 60 bytes.
pub(crate) fn show(bytes: &[u8]) -> String {
    const MAX: usize = 60;
    if bytes.len() <= MAX {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let mut cut = MAX;
    // Do not split a UTF-8 sequence: back up over continuation bytes.
    while cut > 0 && bytes[cut] & 0xC0 == 0x80 {
        cut -= 1;
    }
    format!("{}...", String::from_utf8_lossy(&bytes[..cut]))
}

/// `pg_strtok` (read.c L152-L206) over one text.
///
/// * Space, tab and newline separate tokens.
/// * `(`, `)`, `{` and `}` are tokens by themselves.
/// * Any other run of bytes up to the next separator or special character
///   is a token; a backslash takes the byte after it into the token,
///   whatever that byte is (unless the text ends there).
/// * The text ends at its end or at its first NUL, as a C string does.
#[derive(Clone, Debug)]
pub(crate) struct Tokens<'a> {
    text: &'a [u8],
    pos: usize,
}

impl<'a> Tokens<'a> {
    pub fn new(text: &'a [u8]) -> Self {
        let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
        Tokens {
            text: &text[..end],
            pos: 0,
        }
    }

    /// Where the next call to [`Tokens::next`] starts looking: the end of
    /// the last token.
    pub fn pos(&self) -> usize {
        self.pos
    }

    /// The text up to its first NUL.
    pub fn text(&self) -> &'a [u8] {
        self.text
    }

    /// The next token, or `None` at the end of the text.
    pub fn next(&mut self) -> Option<Token<'a>> {
        let text = self.text;
        let mut i = self.pos;
        while i < text.len() && matches!(text[i], b' ' | b'\n' | b'\t') {
            i += 1;
        }
        if i == text.len() {
            self.pos = i;
            return None;
        }
        let start = i;
        if matches!(text[i], b'(' | b')' | b'{' | b'}') {
            i += 1;
        } else {
            while i < text.len()
                && !matches!(text[i], b' ' | b'\n' | b'\t' | b'(' | b')' | b'{' | b'}')
            {
                i += if text[i] == b'\\' && i + 1 < text.len() {
                    2
                } else {
                    1
                };
            }
        }
        self.pos = i;
        Some(Token {
            start,
            bytes: &text[start..i],
        })
    }

    /// The next token, without consuming it.
    pub fn peek(&self) -> Option<Token<'a>> {
        self.clone().next()
    }
}

/// `debackslash` (read.c L213-L228): drop each protective backslash, keeping
/// the byte after it. A backslash that ends the token stays.
pub(crate) fn debackslash(token: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(token.len());
    let mut i = 0;
    while i < token.len() {
        if token[i] == b'\\' && i + 1 < token.len() {
            i += 1;
        }
        out.push(token[i]);
        i += 1;
    }
    out
}

/// What `nodeTokenType` (read.c L245-L297) makes of a token in a value
/// position. A NULL token (`<>`) is [`TokenType::Other`] there, as in C;
/// check [`Token::is_null`] first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TokenType {
    /// `T_Integer`, with `atoi`'s value.
    Integer(i32),
    /// `T_Float`: the token is the value, verbatim (no `debackslash`).
    Float,
    /// `T_Boolean`.
    Boolean(bool),
    /// `T_String`: `"..."`, the inside `debackslash`ed.
    String,
    /// `T_BitString`: starts with `b` or `x`; `debackslash`ed.
    BitString,
    LeftParen,
    RightParen,
    LeftBrace,
    /// `OTHER_TOKEN`: `<>`, `}`, field names, keywords, labels.
    Other,
}

/// `nodeTokenType(token, length)`.
///
/// A number is an optional sign, then a digit or `.` and a digit. It is an
/// integer when what follows the sign is all digits and, read by
/// `strtoint` (which never sees the sign), fits in an `int`; otherwise it
/// is a float. So `-2147483648` is a `Float`, as in C.
pub(crate) fn token_type(token: &[u8]) -> TokenType {
    let num = match token.first() {
        Some(b'+' | b'-') => &token[1..],
        _ => token,
    };
    let is_number = match num {
        [d, ..] if d.is_ascii_digit() => true,
        [b'.', d, ..] if d.is_ascii_digit() => true,
        _ => false,
    };
    if is_number {
        return match integer_value(num) {
            Some(v) if token[0] == b'-' => TokenType::Integer(-v),
            Some(v) => TokenType::Integer(v),
            None => TokenType::Float,
        };
    }
    match token {
        [b'(', ..] => TokenType::LeftParen,
        [b')', ..] => TokenType::RightParen,
        [b'{', ..] => TokenType::LeftBrace,
        b"true" => TokenType::Boolean(true),
        b"false" => TokenType::Boolean(false),
        [b'"', .., b'"'] => TokenType::String,
        [b'b' | b'x', ..] => TokenType::BitString,
        _ => TokenType::Other,
    }
}

/// `strtoint(s, &endptr, 10)` as `nodeTokenType` checks it: `Some` when
/// `s` is all ASCII digits and fits in an `int`.
fn integer_value(s: &[u8]) -> Option<i32> {
    if s.is_empty() || !s.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let mut v: i32 = 0;
    for &d in s {
        v = v.checked_mul(10)?.checked_add(i32::from(d - b'0'))?;
    }
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tok(s: Option<&str>) -> String {
        let mut out = Vec::new();
        out_token(&mut out, s.map(str::as_bytes));
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn null_and_empty() {
        assert_eq!(tok(None), "<>");
        assert_eq!(tok(Some("")), "\"\"");
    }

    #[test]
    fn leading_escapes() {
        assert_eq!(tok(Some("<x")), "\\<x");
        assert_eq!(tok(Some("\"x")), "\\\"x");
        assert_eq!(tok(Some("1a")), "\\1a");
        assert_eq!(tok(Some("-1")), "\\-1");
        assert_eq!(tok(Some("+.5")), "\\+.5");
        assert_eq!(tok(Some("-x")), "-x");
        assert_eq!(tok(Some("-")), "-");
        assert_eq!(tok(Some("a<b")), "a<b");
    }

    #[test]
    fn inner_escapes() {
        assert_eq!(
            tok(Some("a b(c)\n{d}\t\\")),
            "a\\ b\\(c\\)\\\n\\{d\\}\\\t\\\\"
        );
        assert_eq!(tok(Some("Äbc")), "Äbc");
    }

    #[test]
    fn a_c_string_ends_at_nul() {
        assert_eq!(tok(Some("ab\0cd")), "ab");
        assert_eq!(tok(Some("\0")), "\"\"");
    }

    #[test]
    fn chars() {
        let mut out = Vec::new();
        out_char(&mut out, 0);
        out_char(&mut out, b'p');
        out_char(&mut out, b' ');
        out_char(&mut out, b'0');
        assert_eq!(out, b"<>p\\ \\0");
    }

    fn tokens(s: &str) -> Vec<&str> {
        let mut t = Tokens::new(s.as_bytes());
        let mut v = Vec::new();
        while let Some(x) = t.next() {
            v.push(std::str::from_utf8(x.bytes).unwrap());
        }
        v
    }

    #[test]
    fn pg_strtok_splits_as_read_c_does() {
        assert_eq!(
            tokens("({A :b <> :c (\"x\\ y\" 1)}\t)\n"),
            [
                "(",
                "{",
                "A",
                ":b",
                "<>",
                ":c",
                "(",
                "\"x\\ y\"",
                "1",
                ")",
                "}",
                ")"
            ]
        );
        // A backslash takes any byte into the token, a special one too.
        assert_eq!(tokens("a\\(b\\)c d\\\\"), ["a\\(b\\)c", "d\\\\"]);
        // A backslash at the very end stays in the token.
        assert_eq!(tokens("ab\\"), ["ab\\"]);
        // The text ends at a NUL.
        assert_eq!(tokens("a b\0c"), ["a", "b"]);
        assert_eq!(tokens(" \t\n"), Vec::<&str>::new());
    }

    #[test]
    fn tokens_record_positions() {
        let mut t = Tokens::new(b"  ab (");
        assert_eq!(t.peek().map(|x| x.start), Some(2));
        let ab = t.next().unwrap();
        assert_eq!((ab.start, ab.bytes), (2, &b"ab"[..]));
        assert_eq!(t.pos(), 4);
        assert!(t.next().unwrap().is("("));
        assert_eq!(t.next(), None);
        assert!(Tokens::new(b"<>").next().unwrap().is_null());
        assert!(!Tokens::new(b"\\<>").next().unwrap().is_null());
    }

    #[test]
    fn debackslash_keeps_the_escaped_byte() {
        assert_eq!(debackslash(b"a\\ b\\\\c"), b"a b\\c");
        assert_eq!(debackslash(b"\\1"), b"1");
        assert_eq!(debackslash(b"x\\"), b"x\\");
        assert_eq!(debackslash(b""), b"");
    }

    #[test]
    fn token_types_follow_node_token_type() {
        use TokenType::*;
        assert_eq!(token_type(b"0"), Integer(0));
        assert_eq!(token_type(b"-5"), Integer(-5));
        assert_eq!(token_type(b"+5"), Integer(5));
        assert_eq!(token_type(b"2147483647"), Integer(i32::MAX));
        assert_eq!(token_type(b"-2147483647"), Integer(-i32::MAX));
        // strtoint sees "2147483648", which overflows: a Float, as in C.
        assert_eq!(token_type(b"-2147483648"), Float);
        assert_eq!(token_type(b"9999999999"), Float);
        assert_eq!(token_type(b"1.5"), Float);
        assert_eq!(token_type(b".5"), Float);
        assert_eq!(token_type(b"-.5"), Float);
        assert_eq!(token_type(b"1e10"), Float);
        assert_eq!(token_type(b"1_000"), Float);
        assert_eq!(token_type(b"0x1F"), Float);
        assert_eq!(token_type(b"."), Other);
        assert_eq!(token_type(b"-"), Other);
        assert_eq!(token_type(b"("), LeftParen);
        assert_eq!(token_type(b")"), RightParen);
        assert_eq!(token_type(b"{"), LeftBrace);
        assert_eq!(token_type(b"}"), Other);
        assert_eq!(token_type(b"true"), Boolean(true));
        assert_eq!(token_type(b"false"), Boolean(false));
        assert_eq!(token_type(b"truex"), Other);
        assert_eq!(token_type(b"\"\""), String);
        assert_eq!(token_type(b"\"a\\ b\""), String);
        assert_eq!(token_type(b"\""), Other);
        assert_eq!(token_type(b"b101"), BitString);
        assert_eq!(token_type(b"x1F"), BitString);
        assert_eq!(token_type(b"<>"), Other);
        assert_eq!(token_type(b":name"), Other);
        assert_eq!(token_type(b"A_EXPR"), Other);
    }

    #[test]
    fn show_shortens_long_tokens() {
        assert_eq!(show(b"abc"), "abc");
        let long = "é".repeat(40);
        let shown = show(long.as_bytes());
        assert!(shown.ends_with("..."));
        assert!(shown.len() <= 63);
        assert!(!shown.contains('\u{FFFD}'));
    }
}
