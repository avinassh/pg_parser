//! The canonical token-dump format, shared by golden files, the oracle and
//! `pg-difftest`.
//!
//! One input renders as one line of space-separated items:
//!
//! ```text
//! IDENT@0..1 s="a" '='@1..2 '-'@2..3 IDENT@3..4 s="b" EOF@4..4
//! NOT_LA@0..3 k="not" LIKE@4..8 k="like" EOF@8..8
//! SELECT@0..6 k="select" ERROR 42601 "unterminated quoted string at or near \"'abc\"" cursor=8
//! ```
//!
//! * A token is `NAME@start..end` (byte offsets; see the crate docs, "Spans")
//!   followed by its value, if any: ` s="..."` (string), ` i=N` (integer),
//!   ` k="..."` (keyword, including `_LA` rewrites).
//! * `NAME` is the Bison token name (`IDENT`, `Op`, `LESS_EQUALS`, ...), or
//!   `'c'` for single-byte tokens. Bytes outside `0x21..=0x7e` print as
//!   `'\xNN'`, as the C probe (`spike/probe/lexdump.c`) prints them; none
//!   occur in the current golden files.
//! * The stream ends with `EOF@n..n`, or with
//!   `ERROR <sqlstate> "<message>" cursor=<n>` plus optional ` detail="..."`
//!   and ` hint="..."`. `cursor` is the 1-based character position, 0 for
//!   none. Tokens returned before the error are listed first.
//! * Quoted text escapes `"` and `\` with a backslash, writes newline and tab
//!   as `\n` and `\t`, other bytes below 0x20 and 0x7f as `\xNN`, and any byte
//!   that is not part of valid UTF-8 as `\xNN`; everything else is literal.
//!
//! The format was fixed by the probe that first produced `tests/golden/`;
//! `pg-difftest golden` writes it from the oracle (`src/golden.rs` there), so
//! change the two together. NOTICEs are not part of the format yet:
//! TODO(M2) add ` NOTICE <sqlstate> "<message>"` items in lex order
//! (`pg_oracle::LexRun::notices` has them), and a way to state settings
//! other than the defaults, then move `tests/spec_lexer.rs` into golden
//! files.

use std::borrow::Cow;
use std::fmt::Write as _;

use crate::config::LexConfig;
use crate::diag::PgError;
use crate::keywords;
use crate::token::{Sink, Token, TokenValue};
use crate::{Filter, Lexer, TokenSource};
use pg_grammar_tables::{Grammar, TokenCode};

/// Which stage to dump.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DumpLevel {
    /// `core_yylex` ([`crate::Lexer`]): UIDENT, USCONST and UESCAPE come
    /// through, no `_LA` rewrites.
    Core,
    /// `base_yylex` ([`crate::Filter`]): what the grammar sees.
    Filtered,
}

/// Lex `src` completely and render it in the canonical format (one line,
/// without the two-space indent used in golden files): every token up to
/// and including `EOF@n..n`, or up to the first error, which ends the line.
pub fn dump(src: &str, level: DumpLevel, cfg: LexConfig) -> String {
    let mut buf = Vec::new();
    let mut notices = Vec::new();
    let lexer = Lexer::new(src, cfg);
    let source = lexer.source();
    let mut tokens: Box<dyn TokenSource + '_> = match level {
        DumpLevel::Core => Box::new(lexer),
        DumpLevel::Filtered => Box::new(Filter::new(lexer)),
    };
    let mut out = String::new();
    loop {
        let mut sink = Sink {
            buf: &mut buf,
            notices: &mut notices,
        };
        let result = tokens.next_token(&mut sink);
        if !out.is_empty() {
            out.push(' ');
        }
        match result {
            Ok(token) => {
                write_token(&mut out, &token, source, &buf);
                if token.code == 0 {
                    return out;
                }
            }
            Err(err) => {
                write_error(&mut out, &err, source);
                return out;
            }
        }
    }
}

/// Append `NAME@start..end` and the token's value.
pub fn write_token(out: &mut String, tok: &Token, source: &str, buf: &[u8]) {
    let _ = write!(out, "{}@{}..{}", token_name(tok.code), tok.start, tok.end);
    match tok.value {
        TokenValue::None => {}
        TokenValue::Int(i) => {
            let _ = write!(out, " i={i}");
        }
        TokenValue::Str(span) => {
            out.push_str(" s=");
            write_quoted(out, span.bytes(source, buf));
        }
        TokenValue::Keyword(id) => {
            out.push_str(" k=");
            let name = keywords::all().get(usize::from(id)).map_or("", |k| k.name);
            write_quoted(out, name.as_bytes());
        }
    }
}

/// Append `ERROR <sqlstate> "<message>" cursor=<n>[ detail="..."][ hint="..."]`.
pub fn write_error(out: &mut String, err: &PgError, source: &str) {
    let _ = write!(out, "ERROR {} ", err.sqlstate);
    write_quoted(out, err.message.as_bytes());
    let _ = write!(out, " cursor={}", err.cursor(source));
    if let Some(detail) = &err.detail {
        out.push_str(" detail=");
        write_quoted(out, detail.as_bytes());
    }
    if let Some(hint) = &err.hint {
        out.push_str(" hint=");
        write_quoted(out, hint.as_bytes());
    }
}

/// Display name of an external token code: `'c'` below 256, the Bison
/// symbol name otherwise (`IDENT`, `Op`, `NOT_LA`, ...). `EOF` for 0.
/// [`Grammar::token_name`] holds the spelling rules.
pub fn token_name(code: TokenCode) -> Cow<'static, str> {
    <pg_grammar_tables::active::Pg18 as Grammar>::token_name(code)
}

/// Append `bytes` as a quoted, escaped string (the probe's `pstr`).
pub fn write_quoted(out: &mut String, bytes: &[u8]) {
    out.push('"');
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                    let _ = write!(out, "\\x{:02x}", c as u32);
                }
                c => out.push(c),
            }
        }
        for b in chunk.invalid() {
            let _ = write!(out, "\\x{b:02x}");
        }
    }
    out.push('"');
}

/// Inverse of [`write_quoted`]: parse one quoted string at the start of `s`.
/// Returns the decoded bytes and the rest of `s` after the closing quote.
pub fn read_quoted(s: &str) -> Result<(Vec<u8>, &str), String> {
    let body = s
        .strip_prefix('"')
        .ok_or_else(|| format!("expected '\"' at {s:?}"))?;
    let bytes = body.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => return Ok((out, &body[i + 1..])),
            b'\\' => {
                let esc = *bytes.get(i + 1).ok_or("dangling backslash")?;
                match esc {
                    b'"' | b'\\' => out.push(esc),
                    b'n' => out.push(b'\n'),
                    b't' => out.push(b'\t'),
                    b'x' => {
                        let hex = body.get(i + 2..i + 4).ok_or("short \\x escape")?;
                        out.push(
                            u8::from_str_radix(hex, 16)
                                .map_err(|e| format!("bad \\x escape {hex:?}: {e}"))?,
                        );
                        i += 2;
                    }
                    other => return Err(format!("unknown escape \\{}", other as char)),
                }
                i += 2;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    Err("unterminated quoted string".into())
}

/// One case of a golden file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoldenCase {
    /// 1-based line number of the `INPUT` line, for failure messages.
    pub line: usize,
    /// The decoded input. Never contains NUL (the C probe takes C strings).
    pub input: String,
    /// The expected result line, without its two-space indent.
    pub expected: String,
}

/// Parse a golden file: `#` comment lines, then pairs of
/// `INPUT "<quoted>"` and `  <expected>` lines. Shared by the golden tests of
/// `pg-lexer` and `pg-parser`; see `tests/golden/README.md` in either crate.
pub fn read_golden(text: &str) -> Result<Vec<GoldenCase>, String> {
    let mut cases = Vec::new();
    let mut lines = text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.starts_with('#') && !l.trim().is_empty());
    while let Some((n, line)) = lines.next() {
        let quoted = line
            .strip_prefix("INPUT ")
            .ok_or_else(|| format!("line {}: expected INPUT, got {line:?}", n + 1))?;
        let (input, rest) = read_quoted(quoted).map_err(|e| format!("line {}: {e}", n + 1))?;
        if !rest.is_empty() {
            return Err(format!("line {}: trailing text {rest:?}", n + 1));
        }
        let input = String::from_utf8(input)
            .map_err(|e| format!("line {}: input is not UTF-8: {e}", n + 1))?;
        let (m, result) = lines
            .next()
            .ok_or_else(|| format!("line {}: INPUT without result", n + 1))?;
        let expected = result
            .strip_prefix("  ")
            .ok_or_else(|| format!("line {}: result must be indented by two spaces", m + 1))?;
        cases.push(GoldenCase {
            line: n + 1,
            input,
            expected: expected.to_owned(),
        });
    }
    Ok(cases)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_round_trip() {
        let samples: &[&[u8]] = &[
            b"",
            b"a\"b\\c",
            b"\n\t\x01\x7f",
            "Äbc".as_bytes(),
            b"\xff\xfe x",
        ];
        for &s in samples {
            let mut out = String::new();
            write_quoted(&mut out, s);
            let (back, rest) = read_quoted(&out).unwrap();
            assert_eq!(back, s, "{out}");
            assert_eq!(rest, "");
        }
    }

    /// `write_error` on errors built by the finished helpers gives the
    /// golden files' error text byte for byte.
    #[test]
    fn write_error_matches_golden_lines() {
        use crate::diag::{SqlState, error_at, scanner_yyerror};
        use crate::encoding::invalid_byte_sequence;

        let cases = read_golden(include_str!("../tests/golden/base_yylex_core_cases.txt")).unwrap();
        let expected = |input: &str| -> String {
            let case = cases.iter().find(|c| c.input == input).unwrap();
            let at = case.expected.find("ERROR ").unwrap();
            case.expected[at..].to_owned()
        };
        let written = |err: &PgError, source: &str| {
            let mut out = String::new();
            write_error(&mut out, err, source);
            out
        };

        let src = "😀 /* x";
        let err = scanner_yyerror(src, "unterminated /* comment", 5, 9);
        assert_eq!(written(&err, src), expected(src));

        let src = "E'\\xff'";
        assert_eq!(written(&invalid_byte_sequence(&[0xff]), src), expected(src));

        let src = "e'\\u12'";
        let mut err = error_at(
            SqlState::INVALID_ESCAPE_SEQUENCE,
            "invalid Unicode escape",
            Some(2),
        );
        err.hint = Some("Unicode escapes must be \\uXXXX or \\UXXXXXXXX.".into());
        assert_eq!(written(&err, src), expected(src));
    }

    #[test]
    fn quoted_matches_probe_spelling() {
        let mut out = String::new();
        write_quoted(&mut out, b"at or near \"'a'\n'b'\"");
        assert_eq!(out, r#""at or near \"'a'\n'b'\"""#);
    }

    #[test]
    fn read_golden_pairs() {
        let text = "# header\n# second\nINPUT \"a\\\"b\"\n  X@0..1\nINPUT \"\"\n  EOF@0..0\n";
        let cases = read_golden(text).unwrap();
        assert_eq!(cases.len(), 2);
        assert_eq!(
            cases[0],
            GoldenCase {
                line: 3,
                input: "a\"b".into(),
                expected: "X@0..1".into()
            }
        );
        assert_eq!(cases[1].input, "");
    }
}
