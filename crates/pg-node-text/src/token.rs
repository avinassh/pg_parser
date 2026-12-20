//! `outToken` and `outChar` (outfuncs.c), ported exactly.

/// `outToken(str, s)`: write a string so `pg_strtok` can read it back.
///
/// * `None` (C `NULL`) is `<>`; the empty string is `""`.
/// * A backslash goes before the first character if it is `<`, `"`, a
///   digit, or `+`/`-` followed by a digit or `.`.
/// * A backslash goes before every space, newline, tab, `(`, `)`, `{`, `}`
///   and `\`.
///
/// Works on bytes (C `isdigit` on `unsigned char`, ASCII only); other bytes,
/// including UTF-8 sequences, are copied unchanged.
pub fn out_token(out: &mut String, s: Option<&str>) {
    let Some(s) = s else {
        out.push_str("<>");
        return;
    };
    let b = s.as_bytes();
    if b.is_empty() {
        out.push_str("\"\"");
        return;
    }
    let first_needs_escape = b[0] == b'<'
        || b[0] == b'"'
        || b[0].is_ascii_digit()
        || ((b[0] == b'+' || b[0] == b'-')
            && b.get(1).is_some_and(|&c| c.is_ascii_digit() || c == b'.'));
    if first_needs_escape {
        out.push('\\');
    }
    for c in s.chars() {
        if matches!(c, ' ' | '\n' | '\t' | '(' | ')' | '{' | '}' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
}

/// `outChar(str, c)`: NUL is `<>`, anything else is `outToken` of the
/// one-character string.
pub fn out_char(out: &mut String, c: u8) {
    if c == 0 {
        out.push_str("<>");
        return;
    }
    // C passes a one-byte string; for bytes >= 0x80 that is not valid UTF-8
    // on its own. Raw-tree char fields are ASCII (`relpersistence`,
    // `FKCONSTR_ACTION_*`, ...); assert it rather than guess.
    assert!(c.is_ascii(), "non-ASCII char field {c:#x}");
    let mut buf = [0u8; 4];
    out_token(out, Some((c as char).encode_utf8(&mut buf)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tok(s: Option<&str>) -> String {
        let mut out = String::new();
        out_token(&mut out, s);
        out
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
    fn chars() {
        let mut out = String::new();
        out_char(&mut out, 0);
        out_char(&mut out, b'p');
        out_char(&mut out, b' ');
        assert_eq!(out, "<>p\\ ");
    }
}
