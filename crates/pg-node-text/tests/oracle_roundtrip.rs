//! Level L2 without grammar actions: for every statement the oracle
//! accepts, read the tree text it prints and write it again; the bytes must
//! not change.
//!
//! ```text
//! SQL ──► pg_oracle::parse ──► text ──► read_list ──► Ast ──► list_to_string ──► text'
//!                                                                  text' == text
//! ```
//!
//! The reader is strict (`src/read.rs`), so a text it accepts holds every
//! field in order with a value of the field's kind; the writer must then
//! reproduce PostgreSQL's formatting of each. Inputs: the golden files'
//! inputs, a few for `raw_parser`'s five other modes (type names and
//! PL/pgSQL), and PostgreSQL's regression scripts at the pin (from the
//! oracle's source tree in the cache), split crudely into statements. A
//! tree the oracle cannot print (54001) is not comparable.
//!
//! ```bash
//! cargo test -p pg-node-text --features oracle --test oracle_roundtrip -- --nocapture
//! ```
//!
//! With `TURSO_PG_NODE_TEXT_WRITE=1`, `golden_file_is_what_the_oracle_prints`
//! rewrites the expected lines of the build's major's golden file,
//! `tests/golden/<major>/node_text.txt`, instead of checking them.

#![cfg(feature = "oracle")]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Instant;

mod common;

use pg_ast::Ast;
use pg_lexer::LexConfig;
use pg_lexer::dump::{read_golden, write_input};
use pg_node_text::{first_difference, list_to_string, read_list};
use pg_oracle::{Gucs, ParseVerdict, RawParseMode};

fn gucs(c: LexConfig) -> Gucs {
    Gucs {
        standard_conforming_strings: c.standard_conforming_strings,
        backslash_quote: match c.backslash_quote {
            pg_lexer::BackslashQuote::Off => pg_oracle::BackslashQuote::Off,
            pg_lexer::BackslashQuote::On => pg_oracle::BackslashQuote::On,
            pg_lexer::BackslashQuote::SafeEncoding => pg_oracle::BackslashQuote::SafeEncoding,
        },
        escape_string_warning: c.escape_string_warning,
    }
}

/// What happened to the statements, and the failures in full.
#[derive(Default)]
struct Tally {
    statements: usize,
    rejected: usize,
    compared: usize,
    not_comparable: usize,
    text_bytes: usize,
    failures: Vec<String>,
    /// How often each label was seen, over all compared texts.
    labels: BTreeMap<String, usize>,
}

impl Tally {
    fn check(&mut self, origin: &str, sql: &str, mode: RawParseMode, gucs: Gucs) {
        self.statements += 1;
        let text = match pg_oracle::parse(sql, mode, gucs) {
            ParseVerdict::Reject { .. } => {
                self.rejected += 1;
                return;
            }
            ParseVerdict::Accept {
                node_text: Err(e), ..
            } => {
                // The oracle's own writer failed: `check_stack_depth` in
                // outNode on a deep tree (54001). Not comparable.
                assert_eq!(e.sqlstate, "54001", "{origin}: {e:?}");
                self.not_comparable += 1;
                return;
            }
            ParseVerdict::Accept {
                node_text: Ok(text),
                ..
            } => text,
        };
        self.compared += 1;
        self.text_bytes += text.len();
        count_labels(&text, &mut self.labels);
        let mut ast = Ast::new("");
        let failure = match read_list(&mut ast, &text) {
            Err(e) => format!("read error: {e}"),
            Ok(list) => {
                let again = list_to_string(&ast, list);
                match first_difference(&text, &again) {
                    None if again == text => return,
                    None => "texts differ, but first_difference finds nothing".into(),
                    Some(d) => format!("mismatch: {d}"),
                }
            }
        };
        let mut quoted = String::new();
        write_input(&mut quoted, sql, LexConfig::default());
        self.failures.push(format!(
            "{origin}: {failure}\n    SQL {quoted} ({mode:?})\n    oracle {text}"
        ));
    }
}

/// Count the labels (`{LABEL`) in a text, roughly: a `{` that starts a
/// token is always a node, since outToken escapes every other `{`.
fn count_labels(text: &str, labels: &mut BTreeMap<String, usize>) {
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'{' && (i == 0 || bytes[i - 1] != b'\\') {
            let end = bytes[i + 1..]
                .iter()
                .position(|&c| c == b' ' || c == b'}')
                .map_or(bytes.len(), |p| i + 1 + p);
            *labels.entry(text[i + 1..end].to_owned()).or_default() += 1;
        }
    }
}

/// Every golden file's inputs, with their settings: `(origin, sql, gucs)`.
fn golden_inputs() -> Vec<(String, String, Gucs)> {
    let root = common::repo_root();
    let files = [
        common::golden_file("crates/pg-lexer", "core_yylex_cases.txt"),
        common::golden_file("crates/pg-lexer", "base_yylex_core_cases.txt"),
        common::golden_file("crates/pg-lexer", "base_yylex_filter_cases.txt"),
        common::golden_file("crates/pg-parser", "parse.txt"),
        common::golden(),
    ];
    let mut inputs = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(root.join(&file))
            .unwrap_or_else(|e| panic!("reading {file}: {e}"));
        let cases = read_golden(&text).unwrap_or_else(|e| panic!("{file}: {e}"));
        for case in cases {
            let origin = format!("{file}:{}", case.line);
            inputs.push((origin, case.input, gucs(case.config)));
        }
    }
    inputs
}

/// Inputs for `raw_parser`'s other modes, which the scripts do not reach:
/// PL/pgSQL hands it expressions and assignments, and
/// `typeStringToTypeName` type names (gram.y's `parse_toplevel`,
/// L914-L953).
fn other_modes() -> Vec<(RawParseMode, &'static str)> {
    use RawParseMode::*;
    vec![
        (TypeName, "int"),
        (TypeName, "setof pg_catalog.varchar(10)[]"),
        (TypeName, "timestamp(3) with time zone"),
        (TypeName, "interval day to second(2)"),
        (TypeName, "double precision ARRAY[4]"),
        (PlpgsqlExpr, "a + 1"),
        (
            PlpgsqlExpr,
            "DISTINCT a, b FROM t WHERE c GROUP BY 1 HAVING true ORDER BY 1 LIMIT 1",
        ),
        (PlpgsqlExpr, "x IS NULL AND y"),
        (PlpgsqlAssign1, "x := 1"),
        (PlpgsqlAssign1, "x[1] = f(y)"),
        (PlpgsqlAssign2, "r.f := (SELECT 1)"),
        (PlpgsqlAssign3, "a.b.c[2:3] := ARRAY[1, 2]"),
    ]
}

/// PostgreSQL's regression scripts at the pin the oracle was built from.
fn regression_scripts() -> Vec<PathBuf> {
    let pin = pg_oracle::pin();
    let (tag, commit) = pin.split_once(' ').expect("pin is \"<tag> <commit>\"");
    let cache = match std::env::var_os("TURSO_PG_PARSER_CACHE") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME").expect("HOME is set"))
            .join(".cache/turso-pg-parser"),
    };
    let dir = cache.join(format!("postgres/{tag}-{commit}/src/test/regress/sql"));
    let mut scripts: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("reading {}: {e}", dir.display()))
        .map(|e| e.expect("directory entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "sql"))
        .collect();
    scripts.sort();
    scripts
}

#[test]
fn every_tree_the_oracle_prints_reads_and_writes_back() {
    let started = Instant::now();
    let mut tally = Tally::default();
    for (origin, sql, gucs) in golden_inputs() {
        tally.check(&origin, &sql, RawParseMode::Default, gucs);
    }
    let rejected = tally.rejected;
    for (mode, sql) in other_modes() {
        tally.check(&format!("{mode:?}"), sql, mode, Gucs::default());
    }
    assert_eq!(
        tally.rejected, rejected,
        "the oracle rejects one of other_modes()"
    );
    let golden = tally.statements;
    let scripts = regression_scripts();
    for path in &scripts {
        let bytes = std::fs::read(path).expect("regression script");
        let script = String::from_utf8_lossy(&bytes);
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        for (line, sql) in split(&script) {
            tally.check(
                &format!("{name}:{line}"),
                &sql,
                RawParseMode::Default,
                Gucs::default(),
            );
        }
    }
    let mut report = String::new();
    let _ = writeln!(
        report,
        "{} statements ({golden} golden inputs and inputs for other parse modes, the rest \
         from {} regression scripts) in {:.1?}",
        tally.statements,
        scripts.len(),
        started.elapsed()
    );
    let _ = writeln!(
        report,
        "  compared {} ({:.1} MB of text), not comparable {}, rejected by the oracle {}",
        tally.compared,
        tally.text_bytes as f64 / 1e6,
        tally.not_comparable,
        tally.rejected
    );
    let _ = writeln!(report, "  failing {}", tally.failures.len());
    let generated = pg_ast::NODES
        .iter()
        .filter(|m| m.write != pg_ast::meta::WriteKind::Special)
        .collect::<Vec<_>>();
    let unseen: Vec<&str> = generated
        .iter()
        .filter(|m| !tally.labels.contains_key(m.label))
        .map(|m| m.label)
        .collect();
    let _ = writeln!(
        report,
        "  node types seen: {} of the {} written with braces; not seen: {}",
        generated.len() - unseen.len(),
        generated.len(),
        unseen.join(" ")
    );
    eprintln!("{report}");
    for f in tally.failures.iter().take(20) {
        eprintln!("{f}\n");
    }
    assert!(tally.failures.is_empty(), "{report}");
    assert!(tally.compared > 0);
}

/// The oracle's writer gives up on deep trees (54001 from
/// `check_stack_depth` in outNode; `crates/pg-oracle/tests/depth.rs` pins
/// 1,000 terms as printable and 1,000,000 as not): not comparable, which
/// is neither a pass nor a failure.
#[test]
fn a_tree_too_deep_for_the_oracle_to_print_is_not_comparable() {
    let chain = |terms: usize| format!("SELECT 1{}", " + 1".repeat(terms - 1));
    let mut tally = Tally::default();
    for terms in [1_000, 1_000_000] {
        tally.check(
            &format!("{terms} terms"),
            &chain(terms),
            RawParseMode::Default,
            Gucs::default(),
        );
    }
    assert!(tally.failures.is_empty(), "{:?}", tally.failures);
    assert_eq!((tally.compared, tally.not_comparable), (1, 1));
}

#[test]
fn golden_file_is_what_the_oracle_prints() {
    if std::env::var_os("TURSO_PG_NODE_TEXT_WRITE").is_some() {
        // Rewrite every expected line from the INPUT lines alone.
        let (header, inputs) = common::inputs();
        let mut out = header.join("\n");
        out.push('\n');
        for (line, input, config) in &inputs {
            out.push_str("INPUT ");
            write_input(&mut out, input, *config);
            let printed = oracle_text(*line, input, *config);
            let _ = write!(out, "\n  {}\n", common::encode(&printed));
        }
        std::fs::write(common::repo_root().join(common::golden()), out)
            .expect("writing node_text.txt");
        return;
    }
    let (_, cases) = common::read();
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|case| {
            let printed = oracle_text(case.line, &case.input, case.config);
            let d = first_difference(&printed, &case.expected)?;
            Some(format!("line {}: {d}", case.line + 1))
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "expected lines differ from the oracle:\n{}",
        wrong.join("\n")
    );
}

/// The oracle's text for a golden input, which it must accept and print.
fn oracle_text(line: usize, input: &str, config: LexConfig) -> String {
    match pg_oracle::parse(input, RawParseMode::Default, gucs(config)) {
        ParseVerdict::Accept {
            node_text: Ok(text),
            ..
        } => text,
        other => panic!("line {line}: the oracle does not print a tree: {other:?}"),
    }
}

/// Split a psql script into statements, crudely: at a `;` outside quotes,
/// comments and parentheses. A backslash outside quotes starts a psql
/// meta-command, which runs to the end of its line and is dropped; one
/// that starts with `\g` also ends the statement. After `COPY ... FROM
/// stdin`, the data up to `\.` is skipped. psql also tracks `BEGIN ATOMIC
/// ... END` bodies and variables, which this does not: such statements
/// come out in pieces, which the oracle rejects. Returns each statement
/// with the line it starts on.
fn split(script: &str) -> Vec<(usize, String)> {
    let b = script.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80;
    let mut out = Vec::new();
    let mut cur: Vec<u8> = Vec::new();
    // The line the statement's first non-blank byte is on.
    let mut cur_line: Option<usize> = None;
    let mut line = 1;
    let mut depth = 0usize;
    let mut i = 0;
    while i < b.len() {
        let start = i;
        match b[i] {
            b'-' if b.get(i + 1) == Some(&b'-') => {
                i = line_end(b, i);
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let mut nest = 0;
                while i < b.len() {
                    if b[i..].starts_with(b"/*") {
                        nest += 1;
                        i += 2;
                    } else if b[i..].starts_with(b"*/") {
                        nest -= 1;
                        i += 2;
                        if nest == 0 {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
            q @ (b'\'' | b'"') => {
                let escapes = q == b'\''
                    && i > 0
                    && (b[i - 1] == b'E' || b[i - 1] == b'e')
                    && (i < 2 || !ident(b[i - 2]));
                i += 1;
                while i < b.len() {
                    // A backslash escape in E'...', or a doubled quote.
                    if (escapes && b[i] == b'\\') || (b[i] == q && b.get(i + 1) == Some(&q)) {
                        i += 2;
                    } else if b[i] == q {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
            }
            b'$' if i == 0 || !ident(b[i - 1]) => {
                // `$tag$ ... $tag$`; `$1` is a parameter.
                let after = &b[i + 1..];
                let len = after.iter().position(|&c| !ident(c));
                match len {
                    Some(n) if after[n] == b'$' && (n == 0 || !after[0].is_ascii_digit()) => {
                        let tag = &b[i..i + n + 2];
                        i += n + 2;
                        i = match b[i..].windows(tag.len()).position(|w| w == tag) {
                            Some(p) => i + p + tag.len(),
                            None => b.len(),
                        };
                    }
                    _ => i += 1,
                }
            }
            b'\\' => {
                let end = line_end(b, i);
                let ends_statement = b[i..end].starts_with(b"\\g");
                i = end;
                if ends_statement {
                    finish(&mut cur, &mut cur_line, &mut out);
                    depth = 0;
                }
                continue;
            }
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b';' if depth == 0 => {
                i += 1;
                cur.push(b';');
                let stmt = String::from_utf8_lossy(&cur).to_ascii_lowercase();
                let copy_in = stmt.trim_start().starts_with("copy") && stmt.contains("from stdin");
                finish(&mut cur, &mut cur_line, &mut out);
                if copy_in {
                    // Skip the rest of the line, then the data through the
                    // line that is `\.`.
                    while i < b.len() {
                        let end = line_end(b, i);
                        let data = &b[i..end];
                        i = (end + 1).min(b.len());
                        line += 1;
                        if data == b"\\." {
                            break;
                        }
                    }
                }
                continue;
            }
            _ => i += 1,
        }
        let chunk = &b[start..i.min(b.len())];
        if cur_line.is_none() && chunk.iter().any(|c| !c.is_ascii_whitespace()) {
            cur_line = Some(line);
        }
        line += chunk.iter().filter(|&&c| c == b'\n').count();
        cur.extend_from_slice(chunk);
    }
    finish(&mut cur, &mut cur_line, &mut out);
    out
}

/// The index of the newline that ends the line at `i`, or the end.
fn line_end(b: &[u8], i: usize) -> usize {
    b[i..]
        .iter()
        .position(|&c| c == b'\n')
        .map_or(b.len(), |p| i + p)
}

/// End the statement in `cur`, if it holds more than blanks.
fn finish(cur: &mut Vec<u8>, cur_line: &mut Option<usize>, out: &mut Vec<(usize, String)>) {
    let s = String::from_utf8_lossy(cur).trim().to_owned();
    if let (false, Some(line)) = (s.is_empty(), *cur_line) {
        out.push((line, s));
    }
    cur.clear();
    *cur_line = None;
}

#[test]
fn split_is_crude_but_keeps_quotes_together() {
    let script = "SELECT ';' AS a, $$;$$, E'\\';', \"x;\" -- ;\n FROM t;\n\
                  \\set x 1\nCREATE RULE r AS ON INSERT TO t DO (SELECT 1; SELECT 2);\n\
                  /* ; /* ; */ */ SELECT 2 \\gset\nCOPY t FROM stdin;\n1;2\n\\.\nSELECT $1;";
    let stmts = split(script);
    let texts: Vec<&str> = stmts.iter().map(|(_, s)| s.as_str()).collect();
    assert_eq!(
        texts,
        [
            "SELECT ';' AS a, $$;$$, E'\\';', \"x;\" -- ;\n FROM t;",
            "CREATE RULE r AS ON INSERT TO t DO (SELECT 1; SELECT 2);",
            "/* ; /* ; */ */ SELECT 2",
            "COPY t FROM stdin;",
            "SELECT $1;",
        ]
    );
    let lines: Vec<usize> = stmts.iter().map(|(l, _)| *l).collect();
    assert_eq!(lines, [1, 4, 5, 6, 9]);
}
