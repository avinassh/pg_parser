//! The scanner entry points, `core_yylex` (scan.l) and `base_yylex`
//! (parser.c's lookahead filter), with token values and ends as the golden
//! files record them. Token names are checked against the golden files by
//! `pg-difftest golden`, which knows the grammar's token numbers.
//!
//! `cargo test -p pg-oracle --features oracle`

#![cfg(feature = "oracle")]

use pg_oracle::{BackslashQuote, Gucs, LexLevel, LexRun, Message, TokenValue, lex};

mod common;
use common::scan_l;

fn str_value(s: &str) -> TokenValue {
    TokenValue::Str(s.as_bytes().to_vec())
}

fn keyword(s: &str) -> TokenValue {
    TokenValue::Keyword(s.into())
}

fn spans_and_values(run: &LexRun) -> Vec<(i32, i32, TokenValue)> {
    run.tokens
        .iter()
        .map(|t| (t.start, t.end, t.value.clone()))
        .collect()
}

#[test]
fn values_and_ends() {
    let sql = "SELECT $1, 1.5, 'x', x'1F', b'01', E'a\\nb', 2147483648";
    let run = lex(sql, LexLevel::Core, Gucs::default());
    assert_eq!(run.error, None);
    assert_eq!(run.notices, []);
    assert_eq!(
        spans_and_values(&run),
        [
            (0, 6, keyword("select")),
            (7, 9, TokenValue::Int(1)),
            (9, 10, TokenValue::None),
            (11, 14, str_value("1.5")),
            (14, 15, TokenValue::None),
            (16, 19, str_value("x")),
            (19, 20, TokenValue::None),
            // XCONST and BCONST keep their prefix letter (scan.l L497,
            // L515).
            (21, 26, str_value("x1F")),
            (26, 27, TokenValue::None),
            (28, 33, str_value("b01")),
            (33, 34, TokenValue::None),
            (35, 42, str_value("a\nb")),
            (42, 43, TokenValue::None),
            // Out of int32 range: FCONST, a string (process_integer_literal).
            (44, 54, str_value("2147483648")),
            (54, 54, TokenValue::None),
        ]
    );
    assert_eq!(run.tokens[2].code, u16::from(b','));
    assert_eq!(run.tokens.last().map(|t| t.code), Some(0));
}

#[test]
fn the_filter_rewrites_not_before_in_and_nothing_else() {
    let sql = "a NOT IN (1)";
    let core = lex(sql, LexLevel::Core, Gucs::default());
    let filtered = lex(sql, LexLevel::Filtered, Gucs::default());
    assert_eq!(spans_and_values(&core), spans_and_values(&filtered));
    let codes = |run: &LexRun| run.tokens.iter().map(|t| t.code).collect::<Vec<_>>();
    let (core_codes, filtered_codes) = (codes(&core), codes(&filtered));
    for (i, (c, f)) in core_codes.iter().zip(&filtered_codes).enumerate() {
        // NOT becomes NOT_LA; its value stays the keyword "not".
        assert_eq!(c == f, i != 1, "token {i}: {c} vs {f}");
    }
    assert_eq!(filtered.tokens[1].value, keyword("not"));
}

#[test]
fn the_filter_merges_uescape_into_one_token() {
    let sql = "U&'d!0061t' UESCAPE '!'";
    let core = lex(sql, LexLevel::Core, Gucs::default());
    assert_eq!(
        spans_and_values(&core),
        [
            (0, 11, str_value("d!0061t")),
            (12, 19, keyword("uescape")),
            (20, 23, str_value("!")),
            (23, 23, TokenValue::None),
        ]
    );
    // USCONST, UESCAPE and the SCONST become one SCONST that spans all
    // three (parser.c L253-L296): the end is read after the third token.
    let filtered = lex(sql, LexLevel::Filtered, Gucs::default());
    assert_eq!(
        spans_and_values(&filtered),
        [(0, 23, str_value("dat")), (23, 23, TokenValue::None)]
    );
    assert_eq!(filtered.tokens[0].code, core.tokens[2].code, "SCONST");
}

#[test]
fn an_error_ends_the_run() {
    // Vanilla only: libpg_query lexes this as PARAM, IDENT (patch 09).
    let run = lex("SELECT $1abc", LexLevel::Filtered, Gucs::default());
    assert_eq!(
        run.tokens.iter().map(|t| &t.value).collect::<Vec<_>>(),
        [&keyword("select")]
    );
    assert_eq!(
        run.error,
        Some(Message {
            severity: "ERROR",
            sqlstate: "42601".into(),
            message: "trailing junk after parameter at or near \"$1abc\"".into(),
            detail: None,
            hint: None,
            cursor: 8,
            filename: "scan.l".into(),
            lineno: scan_l::L1236,
        })
    );
}

#[test]
fn scanner_settings_reach_postgresql() {
    let sql = "SELECT 'a\\nb', E'\\''";
    let value = |run: &LexRun, i: usize| -> TokenValue { run.tokens[i].value.clone() };

    // Defaults: standard_conforming_strings on, so '\n' is two characters.
    let run = lex(sql, LexLevel::Core, Gucs::default());
    assert_eq!(run.error, None);
    assert_eq!(value(&run, 1), str_value("a\\nb"));
    assert_eq!(value(&run, 3), str_value("'"));
    assert_eq!(run.notices, []);

    // PostgreSQL 19's scanner has no standard_conforming_strings and no
    // escape_string_warning; the oracle refuses both (csrc/oracle.c).
    #[cfg(feature = "pg18")]
    scs_off_escapes(sql);

    // backslash_quote off: \' is an error even in E'' strings.
    let run = lex(
        sql,
        LexLevel::Core,
        Gucs {
            backslash_quote: BackslashQuote::Off,
            ..Gucs::default()
        },
    );
    let error = run.error.expect("rejected");
    assert_eq!(
        (
            error.sqlstate.as_str(),
            error.message.as_str(),
            error.cursor
        ),
        ("22P06", "unsafe use of \\' in a string literal", 16)
    );
    assert_eq!(run.tokens.len(), 3, "SELECT, the first string and ','");
}

/// PostgreSQL 18 only: `standard_conforming_strings` and
/// `escape_string_warning` reach the scanner.
#[cfg(feature = "pg18")]
fn scs_off_escapes(sql: &str) {
    let value = |run: &LexRun, i: usize| -> TokenValue { run.tokens[i].value.clone() };

    // standard_conforming_strings off: an escape, and a warning
    // (scan.l L1450-L1460, check_escape_warning).
    let gucs = Gucs {
        standard_conforming_strings: false,
        ..Gucs::default()
    };
    let run = lex(sql, LexLevel::Core, gucs);
    assert_eq!(value(&run, 1), str_value("a\nb"));
    assert_eq!(
        run.notices,
        [Message {
            severity: "WARNING",
            sqlstate: "22P06".into(),
            message: "nonstandard use of escape in a string literal".into(),
            detail: None,
            hint: Some("Use the escape string syntax for escapes, e.g., E'\\r\\n'.".into()),
            cursor: 8,
            filename: "scan.l".into(),
            lineno: 1454,
        }]
    );

    // ... unless escape_string_warning is off.
    let run = lex(
        sql,
        LexLevel::Core,
        Gucs {
            escape_string_warning: false,
            ..gucs
        },
    );
    assert_eq!(value(&run, 1), str_value("a\nb"));
    assert_eq!(run.notices, []);
}

/// Claims that `crates/pg-lexer/tests/spec_lexer.rs` made before the
/// golden format could hold notices, other settings and NUL. They are
/// golden lines now (`crates/pg-lexer/tests/golden/`, decision D32);
/// these tests check the same claims field by field.
mod spec_lexer {
    use super::*;

    #[cfg(feature = "pg18")]
    fn scs_off() -> Gucs {
        Gucs {
            standard_conforming_strings: false,
            ..Gucs::default()
        }
    }

    fn only_notice(run: &LexRun) -> &Message {
        assert_eq!(run.error, None);
        assert_eq!(run.notices.len(), 1, "{:?}", run.notices);
        &run.notices[0]
    }

    #[test]
    fn long_identifier_is_truncated_with_notice() {
        let long = "a".repeat(70);
        let run = lex(&long, LexLevel::Core, Gucs::default());
        assert_eq!(
            spans_and_values(&run),
            [
                (0, 70, str_value(&"a".repeat(63))),
                (70, 70, TokenValue::None)
            ]
        );
        let notice = only_notice(&run);
        assert_eq!(
            (notice.severity, notice.sqlstate.as_str(), notice.cursor),
            ("NOTICE", "42622", 0)
        );
        assert_eq!(
            notice.message,
            format!(
                "identifier \"{long}\" will be truncated to \"{}\"",
                "a".repeat(63)
            )
        );

        // A 2-byte character straddling byte 63 is dropped whole.
        let straddle = format!("{}é", "a".repeat(62));
        let run = lex(&straddle, LexLevel::Core, Gucs::default());
        assert_eq!(
            spans_and_values(&run),
            [
                (0, 64, str_value(&"a".repeat(62))),
                (64, 64, TokenValue::None)
            ]
        );
    }

    #[test]
    #[cfg(feature = "pg18")]
    fn scs_off_escapes_warn_once() {
        let run = lex(r"x 'a\nb\tc'", LexLevel::Core, scs_off());
        assert_eq!(
            spans_and_values(&run),
            [
                (0, 1, str_value("x")),
                (2, 11, str_value("a\nb\tc")),
                (11, 11, TokenValue::None),
            ]
        );
        let warning = only_notice(&run);
        assert_eq!(
            (warning.severity, warning.sqlstate.as_str(), warning.cursor),
            ("WARNING", "22P06", 3)
        );
        assert_eq!(
            warning.message,
            "nonstandard use of escape in a string literal"
        );
        assert_eq!(
            warning.hint.as_deref(),
            Some(r"Use the escape string syntax for escapes, e.g., E'\r\n'.")
        );

        let run = lex(r"'\\'", LexLevel::Core, scs_off());
        assert_eq!(
            only_notice(&run).message,
            r"nonstandard use of \\ in a string literal"
        );
        let run = lex(r"'\''", LexLevel::Core, scs_off());
        assert_eq!(
            only_notice(&run).message,
            r"nonstandard use of \' in a string literal"
        );

        let run = lex(r"E'a\nb'", LexLevel::Core, scs_off());
        assert_eq!(run.notices, []);
        let quiet = Gucs {
            escape_string_warning: false,
            ..scs_off()
        };
        let run = lex(r"'a\nb'", LexLevel::Core, quiet);
        assert_eq!(run.notices, []);
    }

    #[test]
    fn backslash_quote_off_rejects_backslash_quote() {
        let off = Gucs {
            backslash_quote: BackslashQuote::Off,
            ..Gucs::default()
        };
        let run = lex(r"E'a\'b'", LexLevel::Core, off);
        assert_eq!(run.tokens, []);
        assert_eq!(
            run.error,
            Some(Message {
                severity: "ERROR",
                sqlstate: "22P06".into(),
                message: r"unsafe use of \' in a string literal".into(),
                detail: None,
                hint: Some(
                    r"Use '' to write quotes in strings. \' is insecure in client-only encodings."
                        .into()
                ),
                cursor: 1,
                filename: "scan.l".into(),
                lineno: scan_l::L712,
            })
        );
        let run = lex(r"E'a\'b'", LexLevel::Core, Gucs::default());
        assert_eq!(
            spans_and_values(&run),
            [(0, 7, str_value("a'b")), (7, 7, TokenValue::None)]
        );
    }

    #[test]
    #[cfg(feature = "pg18")]
    fn unicode_string_requires_scs() {
        let run = lex("U&'x'", LexLevel::Core, scs_off());
        assert_eq!(run.tokens, []);
        assert_eq!(
            run.error,
            Some(Message {
                severity: "ERROR",
                sqlstate: "0A000".into(),
                message: "unsafe use of string constant with Unicode escapes".into(),
                detail: Some(
                    "String constants with Unicode escapes cannot be used when \
                     \"standard_conforming_strings\" is off."
                        .into()
                ),
                hint: None,
                cursor: 1,
                filename: "scan.l".into(),
                lineno: 565,
            })
        );
    }

    /// Decision D6: PostgreSQL reads a C string.
    #[test]
    fn input_stops_at_nul() {
        let run = lex("a\0b", LexLevel::Filtered, Gucs::default());
        assert_eq!(
            spans_and_values(&run),
            [(0, 1, str_value("a")), (1, 1, TokenValue::None)]
        );
    }
}
