//! Golden parse verdicts verified against PostgreSQL, one file per major
//! (`tests/golden/<major>/parse.txt`; see `tests/golden/README.md`): accept
//! with statement spans (level L3), or the exact error (level L1).
//!
//! The trees themselves (level L2) are compared with the oracle's in
//! `tests/parse_oracle.rs`.

use std::sync::LazyLock;

use pg_grammar_tables::active::FEATURE;
use pg_lexer::dump::{read_golden, write_error};
use pg_parser::{ParseOptions, parse};

/// This build's major's golden file.
static PARSE: LazyLock<String> = LazyLock::new(|| {
    let path = format!(
        "{}/tests/golden/{FEATURE}/parse.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {path}: {e}"))
});

/// `OK stmts=[loc:len ...]` or `ERROR <sqlstate> "<msg>" cursor=<n>[ detail=..][ hint=..]`.
fn verdict(sql: &str) -> String {
    match parse(sql, &ParseOptions::default()) {
        Ok(out) => {
            let spans: Vec<String> = out
                .stmt_spans()
                .iter()
                .map(|(loc, len)| format!("{loc}:{len}"))
                .collect();
            format!("OK stmts=[{}]", spans.join(" "))
        }
        Err(f) => {
            let mut s = String::new();
            write_error(&mut s, &f.error, sql);
            s
        }
    }
}

#[test]
fn golden_file_is_well_formed() {
    let cases = read_golden(&PARSE).expect("malformed golden file");
    assert!(!cases.is_empty());
    for case in &cases {
        assert!(
            case.expected.starts_with("OK stmts=[") || case.expected.starts_with("ERROR "),
            "line {}: {}",
            case.line,
            case.expected
        );
    }
}

#[test]
fn parse_verdicts() {
    let mut failures = Vec::new();
    for case in read_golden(&PARSE).expect("malformed golden file") {
        let got = verdict(&case.input);
        if got != case.expected {
            failures.push(format!(
                "parse.txt:{} input {:?}\n  expected: {}\n  got:      {got}",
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
