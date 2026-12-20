//! Golden parse verdicts verified against PostgreSQL 18 (see
//! `tests/golden/README.md`): accept with statement spans (level L3), or the
//! exact error (level L1).
//!
//! The well-formedness test runs today; the comparison is ignored until the
//! parser builds trees (milestone M3). Run it with
//! `cargo test -p pg-parser --test golden -- --include-ignored`.

use pg_lexer::dump::{read_golden, write_error};
use pg_parser::{ParseOptions, parse};

const PARSE: &str = include_str!("golden/parse.txt");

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
    let cases = read_golden(PARSE).expect("malformed golden file");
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
#[ignore = "M3: parser does not build trees yet"]
fn parse_verdicts() {
    let mut failures = Vec::new();
    for case in read_golden(PARSE).expect("malformed golden file") {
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
