//! The canonical token-dump format, shared by golden files, the oracle and
//! `pg-difftest`.
//!
//! One input renders as one line of space-separated items:
//!
//! ```text
//! IDENT@0..1 s="a" '='@1..2 '-'@2..3 IDENT@3..4 s="b" EOF@4..4
//! NOT_LA@0..3 k="not" LIKE@4..8 k="like" EOF@8..8
//! SELECT@0..6 k="select" ERROR 42601 "unterminated quoted string at or near \"'abc\"" cursor=8
//! SCONST@0..6 s="a\nb" EOF@6..6 WARNING 22P06 "nonstandard use of escape in a string literal" cursor=1 hint="Use the escape string syntax for escapes, e.g., E'\\r\\n'."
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
//! * The NOTICEs and WARNINGs raised during the run follow, in the order they
//!   were raised, written like the error but with their own level:
//!   `NOTICE <sqlstate> "<message>" cursor=<n>...` or `WARNING ...`. The
//!   oracle reports them per run, not per token (`pg_oracle::LexRun`), so
//!   the format does not say which token raised them. The fourth example
//!   above is `'a\nb'` with `standard_conforming_strings` off.
//! * Quoted text escapes `"` and `\` with a backslash, writes newline and tab
//!   as `\n` and `\t`, other bytes below 0x20 and 0x7f as `\xNN`, and any byte
//!   that is not part of valid UTF-8 as `\xNN`; everything else is literal.
//!
//! Golden files pair each input with its expected line ([`read_golden`]). An
//! input runs with PostgreSQL's default settings unless its `INPUT` line
//! names others after the quoted text ([`read_input`]):
//!
//! ```text
//! INPUT "'a\\nb'" standard_conforming_strings=off
//!   SCONST@0..6 s="a\nb" EOF@6..6 WARNING 22P06 "nonstandard use of escape in a string literal" cursor=1 hint="Use the escape string syntax for escapes, e.g., E'\\r\\n'."
//! ```
//!
//! The format was fixed by the probe that first produced `tests/golden/`;
//! `pg-difftest golden` writes it from the oracle (`src/golden.rs` there), so
//! change the two together.

use std::borrow::Cow;
use std::fmt::Write as _;

use crate::config::{BackslashQuote, LexConfig};
use crate::diag::{Notice, PgError};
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
/// and including `EOF@n..n`, or up to the first error, then the NOTICEs and
/// WARNINGs raised along the way.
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
                    break;
                }
            }
            Err(err) => {
                write_error(&mut out, &err, source);
                break;
            }
        }
    }
    for notice in &notices {
        out.push(' ');
        write_notice(&mut out, notice, source);
    }
    out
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
    write_message(
        out,
        "ERROR",
        err.sqlstate.as_str(),
        &err.message,
        err.cursor(source),
        err.detail.as_deref(),
        err.hint.as_deref(),
    );
}

/// Append `NOTICE ...` or `WARNING ...`, in the shape of [`write_error`].
pub fn write_notice(out: &mut String, notice: &Notice, source: &str) {
    write_message(
        out,
        notice.severity_name(),
        notice.sqlstate.as_str(),
        &notice.message,
        notice.cursor(source),
        notice.detail.as_deref(),
        notice.hint.as_deref(),
    );
}

/// Append `<LEVEL> <sqlstate> "<message>" cursor=<n>[ detail="..."][ hint="..."]`,
/// the rendering of every message: ours here, the oracle's in `pg-difftest`.
pub fn write_message(
    out: &mut String,
    level: &str,
    sqlstate: &str,
    message: &str,
    cursor: i32,
    detail: Option<&str>,
    hint: Option<&str>,
) {
    let _ = write!(out, "{level} {sqlstate} ");
    write_quoted(out, message.as_bytes());
    let _ = write!(out, " cursor={cursor}");
    if let Some(detail) = detail {
        out.push_str(" detail=");
        write_quoted(out, detail.as_bytes());
    }
    if let Some(hint) = hint {
        out.push_str(" hint=");
        write_quoted(out, hint.as_bytes());
    }
}

/// Display name of an external token code: `'c'` below 256, the Bison
/// symbol name otherwise (`IDENT`, `Op`, `NOT_LA`, ...). `EOF` for 0.
/// [`Grammar::token_name`] holds the spelling rules.
pub fn token_name(code: TokenCode) -> Cow<'static, str> {
    <pg_grammar_tables::Active as Grammar>::token_name(code)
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
    while let Some(&b) = bytes.get(i) {
        match b {
            b'"' => return Ok((out, body.get(i + 1..).unwrap_or_default())),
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
    /// The decoded input. It may contain a NUL (`\x00`), where PostgreSQL
    /// and [`Lexer`] stop reading (decision D6).
    pub input: String,
    /// The settings to run with: PostgreSQL's defaults, except those the
    /// `INPUT` line names ([`read_input`]).
    pub config: LexConfig,
    /// The expected result line, without its two-space indent.
    pub expected: String,
}

/// Parse a golden file: `#` comment lines, then pairs of
/// `INPUT "<quoted>"[ <setting>=<value>...]` and `  <expected>` lines.
/// Shared by the golden tests of `pg-lexer` and `pg-parser`; see
/// `tests/golden/README.md` in either crate.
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
        let (input, config) = read_input(quoted).map_err(|e| format!("line {}: {e}", n + 1))?;
        let (m, result) = lines
            .next()
            .ok_or_else(|| format!("line {}: INPUT without result", n + 1))?;
        let expected = result
            .strip_prefix("  ")
            .ok_or_else(|| format!("line {}: result must be indented by two spaces", m + 1))?;
        cases.push(GoldenCase {
            line: n + 1,
            input,
            config,
            expected: expected.to_owned(),
        });
    }
    Ok(cases)
}

/// Parse the rest of an `INPUT` line: the quoted input, which must be
/// UTF-8, then the settings that differ from PostgreSQL's defaults, each as
/// ` <name>=<value>` with the GUC's name and one of its values:
///
/// | Setting | Values |
/// |---|---|
/// | `standard_conforming_strings` | `on`, `off` (PG 18); `on` (PG 19) |
/// | `backslash_quote` | `on`, `off`, `safe_encoding` |
/// | `escape_string_warning` | `on`, `off` (PG 18 only) |
///
/// These are the only settings the scanner reads (scan.l L1265-L1267).
/// PostgreSQL 19's reads only `backslash_quote`, refuses to turn
/// `standard_conforming_strings` off and has no `escape_string_warning`,
/// so in a PG 19 build those are errors here (decision D70).
pub fn read_input(s: &str) -> Result<(String, LexConfig), String> {
    let line = read_input_line(s)?;
    match line.lacks {
        Some(why) => Err(why),
        None => Ok((line.input, line.config)),
    }
}

/// [`read_input`], except that a well-formed line which sets what this
/// build's PostgreSQL major does not have gives `Ok(None)`, not an error.
/// Lists of inputs without expected results, which every major reads,
/// leave such a line out (decision D70); a golden file, whose expected
/// lines come from one major's oracle, has none.
pub fn read_input_in_major(s: &str) -> Result<Option<(String, LexConfig)>, String> {
    let line = read_input_line(s)?;
    Ok(line.lacks.is_none().then_some((line.input, line.config)))
}

/// An `INPUT` line as [`read_input_line`] reads it.
struct InputLine {
    input: String,
    config: LexConfig,
    /// Why this build's major cannot run it, if it cannot.
    lacks: Option<String>,
}

fn read_input_line(s: &str) -> Result<InputLine, String> {
    let (input, mut rest) = read_quoted(s)?;
    let input = String::from_utf8(input).map_err(|e| format!("input is not UTF-8: {e}"))?;
    let mut config = LexConfig::default();
    let mut lacks = None;
    let mut seen: Vec<&str> = Vec::new();
    while !rest.is_empty() {
        let item = rest
            .strip_prefix(' ')
            .ok_or_else(|| format!("trailing text {rest:?}"))?;
        let (setting, tail) = item.split_at(item.find(' ').unwrap_or(item.len()));
        rest = tail;
        let (name, value) = setting
            .split_once('=')
            .ok_or_else(|| format!("expected <setting>=<value>, got {setting:?}"))?;
        if seen.contains(&name) {
            return Err(format!("{name} is set twice"));
        }
        seen.push(name);
        let bad_value = || format!("{name} cannot be {value:?}");
        let on_off = || match value {
            "on" => Ok(true),
            "off" => Ok(false),
            _ => Err(bad_value()),
        };
        match name {
            "standard_conforming_strings" => {
                config.standard_conforming_strings = on_off()?;
                // PostgreSQL 19's check_standard_conforming_strings
                // (variable.c) refuses `off`.
                if !config.standard_conforming_strings && cfg!(not(feature = "pg18")) {
                    lacks.get_or_insert_with(|| {
                        "standard_conforming_strings cannot be off in PostgreSQL 19".to_owned()
                    });
                }
            }
            "escape_string_warning" => {
                config.escape_string_warning = on_off()?;
                if cfg!(not(feature = "pg18")) {
                    lacks.get_or_insert_with(|| {
                        "PostgreSQL 19 has no escape_string_warning".to_owned()
                    });
                }
            }
            "backslash_quote" => {
                config.backslash_quote = match value {
                    "on" => BackslashQuote::On,
                    "off" => BackslashQuote::Off,
                    "safe_encoding" => BackslashQuote::SafeEncoding,
                    _ => return Err(bad_value()),
                }
            }
            _ => return Err(format!("unknown setting {name:?}")),
        }
    }
    Ok(InputLine {
        input,
        config,
        lacks,
    })
}

/// Append what [`read_input`] reads: the quoted input, then each setting
/// that differs from PostgreSQL's defaults.
pub fn write_input(out: &mut String, input: &str, config: LexConfig) {
    let on_off = |on: bool| if on { "on" } else { "off" };
    let default = LexConfig::default();
    write_quoted(out, input.as_bytes());
    if config.standard_conforming_strings != default.standard_conforming_strings {
        let value = on_off(config.standard_conforming_strings);
        let _ = write!(out, " standard_conforming_strings={value}");
    }
    if config.backslash_quote != default.backslash_quote {
        let value = match config.backslash_quote {
            BackslashQuote::On => "on",
            BackslashQuote::Off => "off",
            BackslashQuote::SafeEncoding => "safe_encoding",
        };
        let _ = write!(out, " backslash_quote={value}");
    }
    if config.escape_string_warning != default.escape_string_warning {
        let value = on_off(config.escape_string_warning);
        let _ = write!(out, " escape_string_warning={value}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::site::scan_l;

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
        use crate::diag::errcodes::ERRCODE_INVALID_ESCAPE_SEQUENCE;
        use crate::diag::{error_at, scanner_yyerror};
        use crate::encoding::invalid_byte_sequence;

        // The golden file of the build's major (tests/golden/<feature>/).
        let path = format!(
            "{}/tests/golden/{}/base_yylex_core_cases.txt",
            env!("CARGO_MANIFEST_DIR"),
            pg_grammar_tables::active::FEATURE
        );
        let cases = read_golden(&std::fs::read_to_string(path).unwrap()).unwrap();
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
        let err = scanner_yyerror(
            scan_l::L483,
            src.as_bytes(),
            "unterminated /* comment",
            5,
            9,
        );
        assert_eq!(written(&err, src), expected(src));

        let src = "E'\\xff'";
        assert_eq!(written(&invalid_byte_sequence(&[0xff]), src), expected(src));

        let src = "e'\\u12'";
        let mut err = error_at(
            scan_l::L700,
            ERRCODE_INVALID_ESCAPE_SEQUENCE,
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
        // The other control characters and DEL as hex escapes.
        let mut out = String::new();
        write_quoted(&mut out, b"\x01\x1f\x7f ~");
        assert_eq!(out, r#""\x01\x1f\x7f ~""#);
    }

    /// A setting may name its default, `on` for a boolean and
    /// `safe_encoding` for `backslash_quote`, in every major; and the
    /// defaults write as the input alone.
    #[test]
    fn read_input_takes_a_setting_at_its_default() {
        for line in [
            r#""x" standard_conforming_strings=on"#,
            r#""x" backslash_quote=safe_encoding"#,
        ] {
            assert_eq!(
                read_input(line),
                Ok(("x".to_owned(), LexConfig::default())),
                "{line}"
            );
        }
        assert_eq!(
            read_input(r#""x" standard_conforming_strings=yes"#),
            Err("standard_conforming_strings cannot be \"yes\"".to_owned())
        );
        let mut line = String::new();
        write_input(&mut line, "x", LexConfig::default());
        assert_eq!(line, r#""x""#);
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
                config: LexConfig::default(),
                expected: "X@0..1".into()
            }
        );
        assert_eq!(cases[1].input, "");
    }

    #[test]
    #[cfg(feature = "pg18")]
    fn read_input_settings() {
        assert_eq!(
            read_input(r#""a\x00b""#),
            Ok(("a\0b".to_owned(), LexConfig::default()))
        );
        let (input, config) = read_input(
            r#""'x'" standard_conforming_strings=off backslash_quote=on escape_string_warning=off"#,
        )
        .unwrap();
        assert_eq!(input, "'x'");
        assert_eq!(
            config,
            LexConfig {
                standard_conforming_strings: false,
                backslash_quote: BackslashQuote::On,
                escape_string_warning: false,
            }
        );
        assert_eq!(
            read_input(r#""" backslash_quote=safe_encoding"#),
            Ok((String::new(), LexConfig::default()))
        );
        for bq in [
            BackslashQuote::On,
            BackslashQuote::Off,
            BackslashQuote::SafeEncoding,
        ] {
            for (scs, esw) in [(true, true), (true, false), (false, true), (false, false)] {
                let config = LexConfig {
                    standard_conforming_strings: scs,
                    backslash_quote: bq,
                    escape_string_warning: esw,
                };
                let mut line = String::new();
                write_input(&mut line, "'a\\'\n", config);
                assert_eq!(read_input(&line), Ok(("'a\\'\n".to_owned(), config)));
                assert_eq!(
                    read_input_in_major(&line),
                    Ok(Some(("'a\\'\n".to_owned(), config)))
                );
            }
        }
        let mut line = String::new();
        write_input(&mut line, "x", LexConfig::default());
        assert_eq!(line, r#""x""#);
        for bad in [
            r#""" x"#,
            r#"""x=on"#,
            r#""" work_mem=1"#,
            r#""" backslash_quote=yes"#,
            r#""" standard_conforming_strings=safe_encoding"#,
            r#""" escape_string_warning=off escape_string_warning=on"#,
            r#""" standard_conforming_strings=off "#,
            r#""\xff""#,
        ] {
            assert!(read_input(bad).is_err(), "{bad}");
        }
    }

    /// PostgreSQL 19's scanner has one setting, `backslash_quote`; an
    /// `INPUT` line that turns `standard_conforming_strings` off or names
    /// `escape_string_warning` describes no PG 19 session (decision D70).
    #[test]
    #[cfg(not(feature = "pg18"))]
    fn read_input_settings() {
        assert_eq!(
            read_input(r#""a\x00b""#),
            Ok(("a\0b".to_owned(), LexConfig::default()))
        );
        assert_eq!(
            read_input(r#""" standard_conforming_strings=on"#),
            Ok((String::new(), LexConfig::default()))
        );
        for bq in [
            BackslashQuote::On,
            BackslashQuote::Off,
            BackslashQuote::SafeEncoding,
        ] {
            let config = LexConfig {
                backslash_quote: bq,
                ..LexConfig::default()
            };
            let mut line = String::new();
            write_input(&mut line, "'a\\'\n", config);
            assert_eq!(read_input(&line), Ok(("'a\\'\n".to_owned(), config)));
        }
        // Settings PostgreSQL 19 does not have: an error for a golden
        // file, a line to leave out for a list of inputs.
        for lacking in [
            r#""" standard_conforming_strings=off"#,
            r#""" escape_string_warning=off"#,
            r#""" escape_string_warning=on"#,
            r#""" backslash_quote=on standard_conforming_strings=off"#,
        ] {
            assert!(read_input(lacking).is_err(), "{lacking}");
            assert_eq!(read_input_in_major(lacking), Ok(None), "{lacking}");
        }
        for bad in [
            r#""" backslash_quote=yes"#,
            r#""" escape_string_warning=yes"#,
            r#""" standard_conforming_strings=off x"#,
            r#""" standard_conforming_strings=off standard_conforming_strings=off"#,
        ] {
            assert!(read_input(bad).is_err(), "{bad}");
            assert!(read_input_in_major(bad).is_err(), "{bad}");
        }
    }

    /// Messages follow the stream, after the error if there is one. The
    /// oracle wrote the same two lines for these inputs into
    /// `tests/golden/pg18/core_yylex_cases.txt` and `base_yylex_core_cases.txt`.
    #[test]
    fn dump_appends_messages() {
        let scs_off = LexConfig {
            standard_conforming_strings: false,
            ..LexConfig::default()
        };
        #[cfg(feature = "pg18")]
        assert_eq!(
            dump(r"'a\nb'", DumpLevel::Core, scs_off),
            r#"SCONST@0..6 s="a\nb" EOF@6..6 WARNING 22P06 "nonstandard use of escape in a string literal" cursor=1 hint="Use the escape string syntax for escapes, e.g., E'\\r\\n'.""#
        );
        // PostgreSQL 19 has no such setting; a PG 19 build ignores it.
        #[cfg(not(feature = "pg18"))]
        assert_eq!(
            dump(r"'a\nb'", DumpLevel::Core, scs_off),
            dump(r"'a\nb'", DumpLevel::Core, LexConfig::default())
        );
        let long = "b".repeat(64);
        assert_eq!(
            dump(&format!("é {long} '"), DumpLevel::Filtered, scs_off),
            format!(
                r#"IDENT@0..2 s="é" IDENT@3..67 s="{short}" ERROR 42601 "unterminated quoted string at or near \"'\"" cursor=68 NOTICE 42622 "identifier \"{long}\" will be truncated to \"{short}\"" cursor=0"#,
                short = &long[..63]
            )
        );
    }
}
