//! Golden token streams verified against PostgreSQL 18 (see
//! `tests/golden/README.md` for provenance and how to add cases).
//!
//! The well-formedness test runs today. The comparison tests are ignored
//! until the lexer exists (milestone M2); run them with
//! `cargo test -p pg-lexer --test golden -- --include-ignored`.

use pg_lexer::LexConfig;
use pg_lexer::dump::{DumpLevel, GoldenCase, dump, read_golden};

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
