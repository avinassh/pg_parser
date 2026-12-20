//! Acceptance tests for the generated PG 18 tables (milestone M0).
//!
//! `tables_equal_bison_c_output` runs GNU Bison 3.8.2. Where Bison is
//! missing it prints a note and passes, unless `TURSO_PG_PARSER_REQUIRE_BISON`
//! is set, as CI's `check-fresh` job sets it.

use std::path::{Path, PathBuf};
use std::process::Command;

use pg_grammar_tables::Grammar;
use pg_grammar_tables::pg18::{Pg18, tok};

#[test]
fn measured_constants() {
    // docs/research/bison_tables_and_driver.md, Q1 (Bison 3.8.2, PG 18 gram.y).
    assert_eq!(Pg18::YYFINAL, 931);
    assert_eq!(Pg18::YYLAST, 123_831);
    assert_eq!(Pg18::YYNTOKENS, 542);
    assert_eq!(Pg18::YYNNTS, 734);
    assert_eq!(Pg18::YYNRULES, 3435);
    assert_eq!(Pg18::YYNSTATES, 6502);
    assert_eq!(Pg18::YYMAXUTOK, 779);
    assert_eq!(Pg18::YYPACT_NINF, -5941);
    assert_eq!(Pg18::YYTABLE_NINF, -3012);
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn tables_come_from_the_vendored_gram_y() {
    // Re-vendoring without regenerating fails here, with no Bison needed.
    let sums =
        std::fs::read_to_string(repo_root().join("vendor/postgres/pg18/SHA256SUMS")).unwrap();
    let line = sums
        .lines()
        .find(|l| l.ends_with("  src/backend/parser/gram.y"))
        .unwrap();
    assert_eq!(
        &line[..64],
        Pg18::GRAM_Y_SHA256,
        "run `cargo xtask gen-grammar --pg 18`"
    );
    let pin = std::fs::read_to_string(repo_root().join("vendor/postgres/pg18/PIN")).unwrap();
    let fields: Vec<&str> = pin.trim_end().split('\t').collect();
    assert_eq!(
        Pg18::SOURCE,
        format!("{} {} {}", fields[0], fields[1], &fields[2][..12])
    );
    assert_eq!(Pg18::BISON_VERSION, "3.8.2");
}

/// Bison's stock yacc.c output for the vendored gram.y, or `None` (with a
/// note) when Bison 3.8.2 is not installed.
fn bison_c_output() -> Option<String> {
    let version = Command::new("bison").arg("--version").output();
    let ok = matches!(&version, Ok(out)
        if String::from_utf8_lossy(&out.stdout).lines().next() == Some("bison (GNU Bison) 3.8.2"));
    if !ok {
        assert!(
            std::env::var_os("TURSO_PG_PARSER_REQUIRE_BISON").is_none(),
            "GNU Bison 3.8.2 is required (TURSO_PG_PARSER_REQUIRE_BISON is set)"
        );
        eprintln!("note: GNU Bison 3.8.2 not found; skipping the comparison with yacc.c");
        return None;
    }
    let dir = std::env::temp_dir().join(format!(
        "turso-pg-parser-tables-test-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let out = Command::new("bison")
        .args(["-Wno-deprecated", "--no-lines", "-o"])
        .arg(dir.join("gram.c"))
        .arg("vendor/postgres/pg18/src/backend/parser/gram.y")
        .current_dir(repo_root())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = std::fs::read_to_string(dir.join("gram.c")).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    Some(text)
}

/// The initializer of `static const <type> <name>[] = { ... };`.
fn c_array<'a>(c: &'a str, name: &str) -> &'a str {
    let decl = c
        .lines()
        .find(|l| l.starts_with("static const ") && l.ends_with(&format!(" {name}[] =")))
        .unwrap_or_else(|| panic!("no {name} in yacc.c output"));
    let start = c.find(decl).unwrap() + decl.len();
    let body = &c[start..];
    &body[body.find('{').unwrap() + 1..body.find("};").unwrap()]
}

fn c_ints(c: &str, name: &str) -> Vec<i32> {
    c_array(c, name)
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().unwrap())
        .collect()
}

fn c_strings(c: &str, name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = c_array(c, name).chars();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            let mut s = String::new();
            loop {
                match chars.next().unwrap() {
                    '"' => break,
                    '\\' => s.push(chars.next().unwrap()),
                    ch => s.push(ch),
                }
            }
            out.push(s);
        }
    }
    out
}

#[test]
fn tables_equal_bison_c_output() {
    let Some(c) = bison_c_output() else { return };
    let check = |name: &str, len: usize, get: &dyn Fn(usize) -> i32| {
        let theirs = c_ints(&c, name);
        assert_eq!(theirs.len(), len, "length of {name}");
        for (i, &want) in theirs.iter().enumerate() {
            assert_eq!(get(i), want, "{name}[{i}]");
        }
    };
    let tokens = usize::from(Pg18::YYMAXUTOK) + 1;
    let states = usize::from(Pg18::YYNSTATES);
    let nterms = usize::from(Pg18::YYNNTS);
    let last = Pg18::YYLAST as usize + 1;
    let rules = usize::from(Pg18::YYNRULES) + 1;
    // Index 0 included: rule numbers are C's (decision D16).
    check("yytranslate", tokens, &|i| {
        i32::from(Pg18::translate(i as u16))
    });
    check("yypact", states, &|i| Pg18::pact(i as u16));
    check("yydefact", states, &|i| i32::from(Pg18::defact(i as u16)));
    check("yypgoto", nterms, &|i| Pg18::pgoto(i as u16));
    check("yydefgoto", nterms, &|i| i32::from(Pg18::defgoto(i as u16)));
    check("yytable", last, &|i| Pg18::table(i));
    check("yycheck", last, &|i| Pg18::check(i));
    check("yyr1", rules, &|i| i32::from(Pg18::r1(i as u16)));
    check("yyr2", rules, &|i| i32::from(Pg18::r2(i as u16)));
    check("yyrline", rules, &|i| Pg18::rule_line(i as u16) as i32);

    let names = c_strings(&c, "yytname");
    let symbols = usize::from(Pg18::YYNTOKENS) + nterms;
    assert_eq!(names.len(), symbols);
    for (kind, name) in names.iter().enumerate() {
        assert_eq!(Pg18::symbol_name(kind as u16), name, "yytname[{kind}]");
    }
}

#[test]
fn accept_is_rule_one() {
    // Rule numbers are those of Bison's C tables (decision D16). Measured with
    // Bison 3.8.2 on the vendored gram.y: yyr1 starts [0, 542, 543], yyr2
    // starts [0, 2, 1], yyrline starts [0, 915, 915], yydefact[931] is 1, and
    // the first action is `case 2: /* parse_toplevel: stmtmulti */`.
    assert_eq!(Pg18::r1(0), 0);
    assert_eq!(Pg18::r2(0), 0);
    assert_eq!(Pg18::rule_signature(0), "");
    assert_eq!(Pg18::rule_signature(1), "$accept: parse_toplevel $end");
    assert_eq!(Pg18::r1(1), Pg18::YYNTOKENS);
    assert_eq!(Pg18::r2(1), 2);
    assert_eq!(Pg18::defact(Pg18::YYFINAL), 1);
    assert_eq!(Pg18::rule_signature(2), "parse_toplevel: stmtmulti");
    assert_eq!(Pg18::rule_line(2), 915);
}

#[test]
fn pact_ninf_states_have_default_reductions() {
    // The driver relies on this: a state that reads no lookahead always reduces
    // (docs/research/bison_tables_and_driver.md, "When errors appear").
    // Measured: 2,911 of 6,502 states have pact == NINF.
    let mut ninf = 0;
    for s in 0..Pg18::YYNSTATES {
        if Pg18::pact(s) == Pg18::YYPACT_NINF {
            ninf += 1;
            if s != Pg18::YYFINAL {
                assert_ne!(
                    Pg18::defact(s),
                    0,
                    "state {s}: pact == NINF but default is error"
                );
            }
        }
    }
    assert_eq!(ninf, 2911);
}

#[test]
fn no_error_productions() {
    // PG 18 gram.y has no `error` productions, so the driver omits error
    // recovery. gen-grammar also asserts this; this test is the runtime twin.
    for r in 1..=Pg18::YYNRULES {
        let sig = Pg18::rule_signature(r);
        let rhs = sig.split_once(':').map(|(_, rhs)| rhs).unwrap_or("");
        assert!(
            !rhs.split_whitespace().any(|s| s == "error"),
            "rule {r} uses error: {sig}"
        );
    }
}

#[test]
fn signatures_agree_with_yyr1_and_yyr2() {
    for r in 1..=Pg18::YYNRULES {
        let sig = Pg18::rule_signature(r);
        let (lhs, rhs) = sig.split_once(": ").unwrap();
        assert_eq!(lhs, Pg18::symbol_name(Pg18::r1(r)), "rule {r}");
        let len = match rhs {
            "%empty" => 0,
            _ => rhs.split(' ').count(),
        };
        assert_eq!(len, usize::from(Pg18::r2(r)), "rule {r}: {sig}");
    }
}

#[test]
fn special_symbols() {
    // Bison 3.6 and later: YYEOF, YYerror and YYUNDEF are symbol kinds 0-2,
    // with these yytname spellings.
    assert_eq!(Pg18::symbol_name(Pg18::YYEOF_KIND), "\"end of file\"");
    assert_eq!(Pg18::symbol_name(1), "error");
    assert_eq!(Pg18::symbol_name(Pg18::YYUNDEF_KIND), "\"invalid token\"");
    assert_eq!(Pg18::translate(0), Pg18::YYEOF_KIND);
    assert_eq!(Pg18::translate(Pg18::YYMAXUTOK + 1), Pg18::YYUNDEF_KIND);
    assert_eq!(Pg18::translate(u16::MAX), Pg18::YYUNDEF_KIND);
    assert_eq!(Pg18::symbol_name(Pg18::YYNTOKENS), "$accept");
    assert_eq!((tok::YYEOF, tok::YYerror, tok::YYUNDEF), (0, 256, 257));
}

#[test]
fn token_names_match_probe_spelling() {
    // The token dump format (crates/pg-lexer/src/dump.rs) prints these
    // names, exactly as spike/probe/lexdump.c does.
    assert_eq!(Pg18::token_name(0), "EOF");
    assert_eq!(Pg18::token_name(u16::from(b'=')), "'='");
    assert_eq!(Pg18::token_name(u16::from(b' ')), "'\\x20'");
    assert_eq!(Pg18::token_name(0x7f), "'\\x7f'");
    assert_eq!(Pg18::token_name(tok::IDENT), "IDENT");
    assert_eq!(tok::IDENT, 258);
    assert_eq!(Pg18::token_name(tok::NOT_LA), "NOT_LA");
    assert_eq!(Pg18::token_name(tok::Op), "Op");
    assert_eq!(Pg18::token_name(tok::YYerror), "?");
    assert_eq!(Pg18::token_name(tok::YYUNDEF), "?");
    assert_eq!(Pg18::token_name(Pg18::YYMAXUTOK + 1), "?");
}
