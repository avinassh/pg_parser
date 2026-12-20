//! Golden token streams verified against PostgreSQL 18 (see
//! `tests/golden/README.md` for provenance and how to add cases).
//!
//! The well-formedness and token-name tests run today. The comparison tests
//! are ignored until the lexer exists (milestone M2); run them with
//! `cargo test -p pg-lexer --test golden -- --include-ignored`.

use std::collections::HashSet;

use pg_grammar_tables::Grammar;
use pg_grammar_tables::active::Pg18;
use pg_lexer::LexConfig;
use pg_lexer::dump::{DumpLevel, GoldenCase, dump, read_golden, read_quoted, token_name};

const CORE: &str = include_str!("golden/core_yylex_cases.txt");
const BASE_CORE: &str = include_str!("golden/base_yylex_core_cases.txt");
const BASE_FILTER: &str = include_str!("golden/base_yylex_filter_cases.txt");

fn cases(text: &str) -> Vec<GoldenCase> {
    read_golden(text).unwrap_or_else(|e| panic!("malformed golden file: {e}"))
}

/// Compare every case and report all mismatches at once.
fn check(file: &str, text: &str, level: DumpLevel) {
    let mut failures = Vec::new();
    for case in cases(text) {
        let got = dump(&case.input, level, LexConfig::default());
        if got != case.expected {
            failures.push(format!(
                "{file}:{} input {:?}\n  expected: {}\n  got:      {got}",
                case.line, case.input, case.expected
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} golden mismatch(es):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn golden_files_are_well_formed() {
    for (name, text) in [
        ("core_yylex_cases.txt", CORE),
        ("base_yylex_core_cases.txt", BASE_CORE),
        ("base_yylex_filter_cases.txt", BASE_FILTER),
    ] {
        let cases = cases(text);
        assert!(!cases.is_empty(), "{name} has no cases");
        for case in &cases {
            assert!(
                !case.input.contains('\0'),
                "{name}:{}: inputs cannot contain NUL",
                case.line
            );
            assert!(
                case.expected
                    .ends_with(&format!("EOF@{0}..{0}", case.input.len()))
                    || case.expected.contains("ERROR "),
                "{name}:{}: a stream ends with EOF@n..n (n = input length) or an ERROR",
                case.line
            );
        }
    }
}

/// The token names in one expected line, in order. An item is
/// `NAME@start..end`, optionally followed by ` s="..."`, ` k="..."` or
/// ` i=N`; the line ends at `ERROR` or after the last item.
fn names_in(line: &str) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    let mut rest = line;
    while !rest.is_empty() && !rest.starts_with("ERROR ") {
        // A quoted name is one byte or `\xNN` between quotes; '@' is never
        // a single-byte token (scan.l's `self` lacks it), so plain names
        // end at the first '@'.
        let name_end = if let Some(inner) = rest.strip_prefix('\'') {
            inner.find('\'').map(|i| i + 2)
        } else {
            rest.find('@')
        }
        .ok_or_else(|| format!("no token name at {rest:?}"))?;
        names.push(rest[..name_end].to_owned());
        rest = rest[name_end..]
            .strip_prefix('@')
            .ok_or_else(|| format!("no '@' after the name at {rest:?}"))?;
        let span_end = rest.find(' ').unwrap_or(rest.len());
        rest = &rest[span_end..];
        if let Some(quoted) = rest
            .strip_prefix(" s=")
            .or_else(|| rest.strip_prefix(" k="))
        {
            rest = read_quoted(quoted)?.1;
        } else if let Some(int) = rest.strip_prefix(" i=") {
            rest = &int[int.find(' ').unwrap_or(int.len())..];
        }
        rest = rest.strip_prefix(' ').unwrap_or(rest);
    }
    Ok(names)
}

/// The probe that wrote the golden files took its token names from gram.h
/// (`spike/probe/lexdump.c`); [`token_name`] takes them from the generated
/// tables. Every name in the golden files must be one that `token_name`
/// gives for some token code.
#[test]
fn golden_token_names_are_grammar_token_names() {
    let known: HashSet<String> = (0..=Pg18::YYMAXUTOK)
        .map(|code| token_name(code).into_owned())
        .collect();
    let mut seen = 0;
    for (name, text) in [
        ("core_yylex_cases.txt", CORE),
        ("base_yylex_core_cases.txt", BASE_CORE),
        ("base_yylex_filter_cases.txt", BASE_FILTER),
    ] {
        for case in cases(text) {
            let names = names_in(&case.expected)
                .unwrap_or_else(|e| panic!("{name}:{}: {e}", case.line + 1));
            // Reaching EOF shows the line was read to its end.
            if !case.expected.contains("ERROR ") {
                assert_eq!(
                    names.last().map(String::as_str),
                    Some("EOF"),
                    "{name}:{}: the stream should end with EOF",
                    case.line + 1
                );
            }
            for token in names {
                assert!(
                    known.contains(&token),
                    "{name}:{}: {token} is not a token name of the grammar",
                    case.line + 1
                );
                seen += 1;
            }
        }
    }
    assert!(seen > 0, "no tokens found");
}

#[test]
#[ignore = "M2: core_yylex not implemented"]
fn core_yylex_cases() {
    check("core_yylex_cases.txt", CORE, DumpLevel::Core);
}

#[test]
#[ignore = "M2: base_yylex not implemented"]
fn base_yylex_core_cases() {
    check("base_yylex_core_cases.txt", BASE_CORE, DumpLevel::Filtered);
}

#[test]
#[ignore = "M2: base_yylex not implemented"]
fn base_yylex_filter_cases() {
    check(
        "base_yylex_filter_cases.txt",
        BASE_FILTER,
        DumpLevel::Filtered,
    );
}
