//! Golden token streams verified against PostgreSQL 18 (see
//! `tests/golden/README.md` for provenance and how to add cases).
//!
//! Besides checking that the files are well formed and name real tokens,
//! each case is lexed with [`dump`] at the file's level, with the settings
//! its `INPUT` line names, and compared with its expected line; and
//! [`scan`] is checked against the core dump of every input.

use std::collections::HashSet;

use pg_grammar_tables::Grammar;
use pg_grammar_tables::active::Pg18;
use pg_lexer::dump::{
    DumpLevel, GoldenCase, dump, read_golden, read_quoted, token_name, write_error, write_notice,
    write_token,
};
use pg_lexer::scan;

const CORE: &str = include_str!("golden/core_yylex_cases.txt");
const BASE_CORE: &str = include_str!("golden/base_yylex_core_cases.txt");
const BASE_FILTER: &str = include_str!("golden/base_yylex_filter_cases.txt");

const FILES: [(&str, &str); 3] = [
    ("core_yylex_cases.txt", CORE),
    ("base_yylex_core_cases.txt", BASE_CORE),
    ("base_yylex_filter_cases.txt", BASE_FILTER),
];

fn cases(text: &str) -> Vec<GoldenCase> {
    read_golden(text).unwrap_or_else(|e| panic!("malformed golden file: {e}"))
}

/// Compare every case and report all mismatches at once.
fn check(file: &str, text: &str, level: DumpLevel) {
    let mut failures = Vec::new();
    for case in cases(text) {
        let got = dump(&case.input, level, case.config);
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

/// One expected line, taken apart: each token as `(name, "start..end")`,
/// then the level of each message (`ERROR`, `NOTICE`, `WARNING`).
struct Line {
    tokens: Vec<(String, String)>,
    levels: Vec<String>,
}

/// Split an expected line into its items. A token is `NAME@start..end`,
/// optionally followed by ` s="..."`, ` k="..."` or ` i=N`; a message is
/// `LEVEL sqlstate "message" cursor=N`, optionally followed by
/// ` detail="..."` and ` hint="..."`.
fn split_line(line: &str) -> Result<Line, String> {
    const LEVELS: [&str; 3] = ["ERROR ", "NOTICE ", "WARNING "];
    let mut tokens = Vec::new();
    let mut rest = line;
    while !rest.is_empty() && !LEVELS.iter().any(|l| rest.starts_with(l)) {
        // A quoted name is one byte or `\xNN` between quotes; '@' is never
        // a single-byte token (scan.l's `self` lacks it), so plain names
        // end at the first '@'.
        let name_end = if let Some(inner) = rest.strip_prefix('\'') {
            inner.find('\'').map(|i| i + 2)
        } else {
            rest.find('@')
        }
        .ok_or_else(|| format!("no token name at {rest:?}"))?;
        let name = rest[..name_end].to_owned();
        rest = rest[name_end..]
            .strip_prefix('@')
            .ok_or_else(|| format!("no '@' after the name at {rest:?}"))?;
        let span_end = rest.find(' ').unwrap_or(rest.len());
        tokens.push((name, rest[..span_end].to_owned()));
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
    let mut levels = Vec::new();
    while !rest.is_empty() {
        let (level, tail) = rest
            .split_once(' ')
            .ok_or_else(|| format!("no message at {rest:?}"))?;
        if !LEVELS.contains(&format!("{level} ").as_str()) {
            return Err(format!("expected ERROR, NOTICE or WARNING at {rest:?}"));
        }
        levels.push(level.to_owned());
        let (sqlstate, tail) = tail
            .split_once(' ')
            .ok_or_else(|| format!("no SQLSTATE at {tail:?}"))?;
        if sqlstate.len() != 5 {
            return Err(format!("bad SQLSTATE {sqlstate:?}"));
        }
        let tail = read_quoted(tail)?.1;
        let cursor = tail
            .strip_prefix(" cursor=")
            .ok_or_else(|| format!("no cursor at {tail:?}"))?;
        rest = &cursor[cursor.find(' ').unwrap_or(cursor.len())..];
        for field in [" detail=", " hint="] {
            if let Some(quoted) = rest.strip_prefix(field) {
                rest = read_quoted(quoted)?.1;
            }
        }
        rest = rest.strip_prefix(' ').unwrap_or(rest);
    }
    Ok(Line { tokens, levels })
}

/// Each line is tokens, then `EOF@n..n` (`n` the length of the input up to
/// any NUL) or one ERROR, then any NOTICEs and WARNINGs.
#[test]
fn golden_files_are_well_formed() {
    for (name, text) in FILES {
        let cases = cases(text);
        assert!(!cases.is_empty(), "{name} has no cases");
        for case in &cases {
            let line = split_line(&case.expected)
                .unwrap_or_else(|e| panic!("{name}:{}: {e}", case.line + 1));
            let n = case.input.find('\0').unwrap_or(case.input.len());
            let ends_at_eof = line.tokens.last() == Some(&("EOF".to_owned(), format!("{n}..{n}")));
            let error = line.levels.first().map(String::as_str) == Some("ERROR");
            assert!(
                ends_at_eof != error,
                "{name}:{}: a stream ends with EOF@{n}..{n} or with an ERROR",
                case.line + 1
            );
            assert!(
                line.levels.iter().skip(1).all(|level| level != "ERROR"),
                "{name}:{}: one ERROR at most, before the notices",
                case.line + 1
            );
        }
    }
}

/// Every name in the golden files must be one that [`token_name`] gives for
/// some token code. `pg-difftest golden` writes them with `token_name` from
/// the oracle's token numbers; this catches a line edited by hand.
#[test]
fn golden_token_names_are_grammar_token_names() {
    let known: HashSet<String> = (0..=Pg18::YYMAXUTOK)
        .map(|code| token_name(code).into_owned())
        .collect();
    let mut seen = 0;
    for (name, text) in FILES {
        for case in cases(text) {
            let line = split_line(&case.expected)
                .unwrap_or_else(|e| panic!("{name}:{}: {e}", case.line + 1));
            for (token, _) in line.tokens {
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
fn core_yylex_cases() {
    check("core_yylex_cases.txt", CORE, DumpLevel::Core);
}

#[test]
fn base_yylex_core_cases() {
    check("base_yylex_core_cases.txt", BASE_CORE, DumpLevel::Filtered);
}

#[test]
fn base_yylex_filter_cases() {
    check(
        "base_yylex_filter_cases.txt",
        BASE_FILTER,
        DumpLevel::Filtered,
    );
}

/// [`scan`] is [`pg_lexer::Lexer`] run to the end of the input, as
/// libpg_query's `pg_query_scan` runs `core_yylex`: on every golden input
/// it gives the core dump's tokens without `EOF@n..n` and its notices, or,
/// where the dump ends in an error, only that error and the notices. For
/// `core_yylex_cases.txt` the core dump is the oracle's line
/// (`core_yylex_cases` above).
#[test]
fn scan_gives_the_core_tokens_without_eof() {
    let mut failures = Vec::new();
    let mut scanned = 0;
    for (file, text) in FILES {
        for case in cases(text) {
            let core = dump(&case.input, DumpLevel::Core, case.config);
            let source = case.input.split('\0').next().unwrap_or_default();
            let mut got = String::new();
            let same = match scan(&case.input, case.config) {
                Ok(out) => {
                    for token in out.tokens() {
                        write_token(&mut got, token, out.source(), out.buf());
                        got.push(' ');
                    }
                    let n = out.source().len();
                    got.push_str(&format!("EOF@{n}..{n}"));
                    for notice in out.notices() {
                        got.push(' ');
                        write_notice(&mut got, notice, out.source());
                    }
                    got == core
                }
                Err(failure) => {
                    write_error(&mut got, &failure.error, source);
                    for notice in &failure.notices {
                        got.push(' ');
                        write_notice(&mut got, notice, source);
                    }
                    core.ends_with(&got)
                }
            };
            scanned += 1;
            if !same {
                failures.push(format!(
                    "{file}:{} input {:?}\n  core dump: {core}\n  scan:      {got}",
                    case.line, case.input
                ));
            }
        }
    }
    assert!(scanned > 100, "only {scanned} golden inputs");
    assert!(
        failures.is_empty(),
        "{} difference(s):\n{}",
        failures.len(),
        failures.join("\n")
    );
}
