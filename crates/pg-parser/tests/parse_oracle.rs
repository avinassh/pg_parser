//! `Parser::parse` against vanilla PostgreSQL's `raw_parser` (`pg-oracle`),
//! at the levels of the exactness contract (crate docs):
//!
//! | Level | When | Compared |
//! |---|---|---|
//! | L0 | every input | accept or reject |
//! | L1 | both reject | SQLSTATE, message, cursor, detail and hint |
//! | L2 | both accept | the `nodeToStringWithLocations` text, byte for byte, through `pg-node-text` |
//! | L3 | both accept | `stmt_location` / `stmt_len` of every RawStmt |
//!
//! and the NOTICEs and WARNINGs, in order, the same way as errors. Every
//! level must hold for every input; the test also prints how many trees it
//! compared per statement class (the label of the statement node under
//! RawStmt). A tree the oracle cannot print (54001 from
//! `check_stack_depth` in outNode) is not comparable.
//!
//! Inputs: the golden files' inputs with their scanner settings, [`EXTRA`]
//! (statements for the rules the action ports touched; the oracle gives
//! their expected trees, nothing here is hand-written), the statements of
//! `crates/pg-difftest/inputs/recognizer.txt` and, in the other parse
//! modes, `inputs/modes.txt`, chosen to reach what no other input reaches
//! ([`chosen_inputs`], [`mode_inputs`]), and PostgreSQL's regression
//! scripts at the pin, from the oracle's source tree in the cache, cut at
//! semicolons by [`split`]. They are this crate's quickest comparison of
//! the lexer, the driver and the runtime with PostgreSQL, the test that
//! cargo-mutants runs on each mutant (`scripts/mutants.sh`, decision
//! D131).
//!
//! ```bash
//! cargo test -p pg-parser --features oracle --test parse_oracle -- --nocapture
//! ```

#![cfg(feature = "oracle")]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::time::Instant;

use pg_lexer::LexConfig;
use pg_lexer::dump::{read_golden, read_input, read_input_in_major, write_input};
use pg_node_text::{first_difference, list_to_string};
use pg_oracle::{Gucs, Message, ParseVerdict};
use pg_parser::{Notice, ParseOptions, ParseOutput, Parser, PgError, RawParseMode};

/// Set by `scripts/mutants.sh` for the tests that it runs on each mutant:
/// the first failure ends the test, since one is all that cargo-mutants
/// needs to count the mutant caught, and the other inputs would cost it
/// most of a run (decision D131).
const STOP_AT_FIRST_FAILURE: &str = "PG_PARSER_STOP_AT_FIRST_FAILURE";

/// Inputs for the rules whose actions needed more than the first
/// translator: the six hand ports, and the 29 actions the translator
/// learned later (unary plus, shifts, List elements, OID constants).
/// Errors are inputs too: L0 checks that both sides reject them.
const EXTRA: &[&str] = &[
    // joined_table with USING (List elements cast to List)
    "SELECT * FROM a JOIN b USING (x) AS j",
    "SELECT * FROM a LEFT JOIN b USING (x, y) AS j WHERE j.x > 0",
    "SELECT * FROM a FULL JOIN b USING (x)",
    "SELECT * FROM a JOIN b ON a.x = b.x",
    "SELECT * FROM a NATURAL RIGHT JOIN b CROSS JOIN c",
    "SELECT * FROM (a JOIN b USING (x)) AS ab(p, q)",
    // case_expr, explicit_row and implicit_row (InvalidOid)
    "SELECT CASE WHEN a THEN 1 WHEN b THEN 2 ELSE 3 END",
    "SELECT CASE x WHEN 1 THEN 'one' END",
    "SELECT ROW(1, 2), ROW(), ROW(a.*), (1, 'x'), (a, b) = (c, d)",
    // frame_extent (shifts), and its four errors
    "SELECT sum(x) OVER (ORDER BY y ROWS BETWEEN 1 PRECEDING AND CURRENT ROW) FROM t",
    "SELECT sum(x) OVER (RANGE BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) FROM t",
    "SELECT sum(x) OVER (GROUPS BETWEEN CURRENT ROW AND 2 FOLLOWING EXCLUDE TIES) FROM t",
    "SELECT count(*) OVER w FROM t WINDOW w AS (PARTITION BY a ROWS 3 PRECEDING)",
    "SELECT sum(x) OVER (ROWS BETWEEN UNBOUNDED FOLLOWING AND CURRENT ROW) FROM t",
    "SELECT sum(x) OVER (ROWS BETWEEN CURRENT ROW AND UNBOUNDED PRECEDING) FROM t",
    "SELECT sum(x) OVER (ROWS BETWEEN CURRENT ROW AND 1 PRECEDING) FROM t",
    "SELECT sum(x) OVER (ROWS BETWEEN 1 FOLLOWING AND CURRENT ROW) FROM t",
    // TableFuncElement (InvalidOid)
    "SELECT * FROM f() AS t(a int, b text COLLATE \"C\")",
    "SELECT * FROM ROWS FROM (f() AS (a int), g()) WITH ORDINALITY",
    // opt_interval: the hand ports and their neighbours
    "SELECT INTERVAL '1' DAY TO SECOND(3), INTERVAL '1' HOUR TO SECOND",
    "SELECT INTERVAL '1' MINUTE TO SECOND(2), INTERVAL '1' DAY TO MINUTE",
    "SELECT '1'::interval day to second, CAST('1' AS interval hour to second(1))",
    "SELECT INTERVAL(2) '1', INTERVAL '1' YEAR TO MONTH, INTERVAL '1' SECOND(4)",
    // zone_value (hand port) and its error
    "SET TIME ZONE INTERVAL '+00:00' HOUR TO MINUTE",
    "SET TIME ZONE INTERVAL '1' HOUR",
    "SET TIME ZONE INTERVAL '1' DAY TO SECOND",
    "SET TIME ZONE INTERVAL(3) '1'",
    // AexprConst with a type modifier (hand port) and its two errors; the
    // last is the fuzzer's: a literal after a call
    "SELECT foo(1) 'x', pg_catalog.varchar(5) 'y', \"my type\"(1, 'a') 'z'",
    "SELECT foo(a => 1) 'x'",
    "SELECT foo(1, b := 2) 'x'",
    "SELECT foo(1 ORDER BY 2) 'x'",
    "SELECT crc32('')'');",
    // json_table (hand port) and its error
    "SELECT * FROM JSON_TABLE('{}'::jsonb, '$' COLUMNS (a int PATH '$.a'))",
    "SELECT * FROM JSON_TABLE(j, '$.x' AS p PASSING 1 AS y COLUMNS (n FOR ORDINALITY) \
     ERROR ON ERROR) jt",
    "SELECT * FROM JSON_TABLE('{}'::jsonb, 1 COLUMNS (a int))",
    "SELECT * FROM JSON_TABLE('{}'::jsonb, NULL COLUMNS (a int))",
    // unary plus: SignedIconst, add_drop, AlterRoleStmt
    "CREATE SEQUENCE s START +5 INCREMENT BY -1",
    "ALTER GROUP g ADD USER u, v",
    "ALTER EXTENSION e DROP TABLE t",
    "ALTER ROLE r WITH SUPERUSER",
    "ALTER USER r PASSWORD 'x' VALID UNTIL 'infinity'",
    // lock modes
    "LOCK t",
    "LOCK TABLE t IN SHARE MODE",
    "LOCK t IN ROW EXCLUSIVE MODE NOWAIT",
    "LOCK ONLY t, u IN ACCESS EXCLUSIVE MODE",
    "LOCK t IN SHARE UPDATE EXCLUSIVE MODE",
    "LOCK t IN SHARE ROW EXCLUSIVE MODE",
    "LOCK t IN ACCESS SHARE MODE",
    "LOCK t IN ROW SHARE MODE",
    "LOCK t IN EXCLUSIVE MODE",
    // the other InvalidOid users
    "CREATE TABLE t (a int, b text COLLATE \"C\" NOT NULL)",
    "CREATE TABLE t OF ty (a WITH OPTIONS NOT NULL, b DEFAULT 1)",
    "CREATE TABLE t (LIKE s INCLUDING ALL EXCLUDING STATISTICS)",
    "CREATE TEMP SEQUENCE IF NOT EXISTS s",
    "CREATE UNIQUE INDEX CONCURRENTLY IF NOT EXISTS i ON t USING gist (a, (b + 1)) \
     INCLUDE (c) NULLS NOT DISTINCT WITH (fillfactor = 50) WHERE d",
    "CREATE INDEX ON t (a)",
    "VACUUM (ANALYZE) t (a, b), u",
];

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

/// `ERROR 42601 "..." cursor=7 detail=".." hint=".."`, for either side.
fn message(
    severity: &str,
    sqlstate: &str,
    text: &str,
    cursor: i32,
    detail: Option<&str>,
    hint: Option<&str>,
) -> String {
    let mut s = format!("{severity} {sqlstate} {text:?} cursor={cursor}");
    if let Some(d) = detail {
        let _ = write!(s, " detail={d:?}");
    }
    if let Some(h) = hint {
        let _ = write!(s, " hint={h:?}");
    }
    s
}

fn ours(e: &PgError, sql: &str) -> String {
    let (detail, hint) = (e.detail.as_deref(), e.hint.as_deref());
    message(
        "ERROR",
        e.sqlstate.as_str(),
        &e.message,
        e.cursor(sql),
        detail,
        hint,
    )
}

fn theirs(m: &Message) -> String {
    let (detail, hint) = (m.detail.as_deref(), m.hint.as_deref());
    message(m.severity, &m.sqlstate, &m.message, m.cursor, detail, hint)
}

/// The labels of the statement nodes in a printed list of RawStmts, as
/// one class: `SELECTSTMT`, or `INSERTSTMT+SELECTSTMT` for a mixed list.
fn class(text: &str) -> String {
    let mut labels: Vec<&str> = text
        .match_indices("{RAWSTMT :stmt {")
        .map(|(i, m)| {
            let rest = &text[i + m.len()..];
            let end = rest.find([' ', '}']).unwrap_or(rest.len());
            &rest[..end]
        })
        .collect();
    labels.sort_unstable();
    labels.dedup();
    labels.join("+")
}

#[derive(Default)]
struct ClassTally {
    compared: usize,
    equal: usize,
}

#[derive(Default)]
struct Tally {
    inputs: usize,
    accepted: usize,
    rejected: usize,
    not_comparable: usize,
    classes: BTreeMap<String, ClassTally>,
    failures: Vec<String>,
}

impl Tally {
    fn check(&mut self, parser: &mut Parser, origin: &str, sql: &str, lex: LexConfig) {
        self.check_mode(parser, origin, sql, RawParseMode::Default, lex);
    }

    /// [`Tally::compare_input`], then, where [`STOP_AT_FIRST_FAILURE`] is
    /// set, a panic at the first failure.
    fn check_mode(
        &mut self,
        parser: &mut Parser,
        origin: &str,
        sql: &str,
        mode: RawParseMode,
        lex: LexConfig,
    ) {
        let before = self.failures.len();
        self.compare_input(parser, origin, sql, mode, lex);
        if self.failures.len() > before && std::env::var_os(STOP_AT_FIRST_FAILURE).is_some() {
            panic!("{}", self.failures.join("\n"));
        }
    }

    fn compare_input(
        &mut self,
        parser: &mut Parser,
        origin: &str,
        sql: &str,
        mode: RawParseMode,
        lex: LexConfig,
    ) {
        self.inputs += 1;
        let mut quoted = String::new();
        write_input(&mut quoted, sql, lex);
        if mode != RawParseMode::Default {
            let _ = write!(quoted, " ({mode:?})");
        }
        let opts = ParseOptions { mode, lex };
        let oracle_mode = match mode {
            RawParseMode::Default => pg_oracle::RawParseMode::Default,
            RawParseMode::TypeName => pg_oracle::RawParseMode::TypeName,
            RawParseMode::PlpgsqlExpr => pg_oracle::RawParseMode::PlpgsqlExpr,
            RawParseMode::PlpgsqlAssign1 => pg_oracle::RawParseMode::PlpgsqlAssign1,
            RawParseMode::PlpgsqlAssign2 => pg_oracle::RawParseMode::PlpgsqlAssign2,
            RawParseMode::PlpgsqlAssign3 => pg_oracle::RawParseMode::PlpgsqlAssign3,
        };
        let oracle = pg_oracle::parse(sql, oracle_mode, gucs(lex));
        let got = match catch_unwind(AssertUnwindSafe(|| parser.parse(sql, &opts))) {
            Ok(got) => got,
            Err(panic) => {
                let what = panic
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                    .unwrap_or_default();
                self.failures
                    .push(format!("{origin}: panic: {what}\n    SQL {quoted}"));
                *parser = Parser::new();
                return;
            }
        };
        match (got, oracle) {
            (Err(f), ParseVerdict::Reject { error, notices }) => {
                self.rejected += 1;
                let (mine, expected) = (ours(&f.error, sql), theirs(&error));
                if mine != expected {
                    self.failures.push(format!(
                        "{origin}: L1\n    SQL {quoted}\n    ours   {mine}\n    oracle {expected}"
                    ));
                }
                self.notices(origin, &quoted, sql, &f.notices, &notices);
            }
            (Err(f), ParseVerdict::Accept { .. }) => self.failures.push(format!(
                "{origin}: L0: we reject what PostgreSQL accepts\n    SQL {quoted}\n    ours {}",
                ours(&f.error, sql)
            )),
            (Ok(out), ParseVerdict::Reject { error, .. }) => {
                self.failures.push(format!(
                    "{origin}: L0: we accept what PostgreSQL rejects\n    SQL {quoted}\n    \
                     oracle {}",
                    theirs(&error)
                ));
                parser.recycle(out);
            }
            (
                Ok(out),
                ParseVerdict::Accept {
                    node_text,
                    stmts,
                    notices,
                },
            ) => {
                self.accepted += 1;
                let spans = out.stmt_spans();
                if spans != stmts {
                    self.failures.push(format!(
                        "{origin}: L3: spans {spans:?}, PostgreSQL {stmts:?}\n    SQL {quoted}"
                    ));
                }
                self.notices(origin, &quoted, sql, &out.notices, &notices);
                match node_text {
                    Err(e) => {
                        assert_eq!(e.sqlstate, "54001", "{origin}: {e:?}");
                        self.not_comparable += 1;
                    }
                    Ok(expected) => self.compare(origin, &quoted, &expected, &out),
                }
                parser.recycle(out);
            }
        }
    }

    /// NOTICEs and WARNINGs, in order.
    fn notices(
        &mut self,
        origin: &str,
        quoted: &str,
        sql: &str,
        got: &[Notice],
        oracle: &[Message],
    ) {
        let mine: Vec<String> = got
            .iter()
            .map(|n| {
                let (detail, hint) = (n.detail.as_deref(), n.hint.as_deref());
                let (sqlstate, cursor) = (n.sqlstate.as_str(), n.cursor(sql));
                message(
                    n.severity_name(),
                    sqlstate,
                    &n.message,
                    cursor,
                    detail,
                    hint,
                )
            })
            .collect();
        let expected: Vec<String> = oracle.iter().map(theirs).collect();
        if mine != expected {
            self.failures.push(format!(
                "{origin}: notices\n    SQL {quoted}\n    ours   {mine:?}\n    oracle {expected:?}"
            ));
        }
    }

    /// Level L2 for one accepted input.
    fn compare(&mut self, origin: &str, quoted: &str, expected: &str, out: &ParseOutput) {
        let actual = list_to_string(&out.ast, out.stmts);
        let class = class(expected);
        let tally = self.classes.entry(class.clone()).or_default();
        tally.compared += 1;
        if actual == expected {
            tally.equal += 1;
            return;
        }
        let at = first_difference(expected, &actual).unwrap_or_else(|| "the texts differ".into());
        self.failures
            .push(format!("{origin}: L2: {at}\n    SQL {quoted}"));
    }

    fn report(&self, started: Instant) -> String {
        let mut r = String::new();
        let _ = writeln!(
            r,
            "{} inputs in {:.1?}: {} accepted by both, {} rejected by both, {} not comparable \
             (54001)",
            self.inputs,
            started.elapsed(),
            self.accepted,
            self.rejected,
            self.not_comparable
        );
        let _ = writeln!(r, "  L2 by statement class, equal / compared:");
        for (class, t) in &self.classes {
            let class = if class.is_empty() { "(none)" } else { class };
            let _ = writeln!(r, "    {class:<36} {} / {}", t.equal, t.compared);
        }
        let _ = writeln!(r, "  failing: {}", self.failures.len());
        r
    }
}

/// Every golden file's inputs, with their settings: `(origin, sql, lex)`.
fn golden_inputs() -> Vec<(String, String, LexConfig)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let files = [
        "crates/pg-lexer/tests/golden/{}/core_yylex_cases.txt",
        "crates/pg-lexer/tests/golden/{}/base_yylex_core_cases.txt",
        "crates/pg-lexer/tests/golden/{}/base_yylex_filter_cases.txt",
        "crates/pg-parser/tests/golden/{}/parse.txt",
        "crates/pg-node-text/tests/golden/{}/node_text.txt",
    ]
    .map(|f| f.replace("{}", pg_grammar_tables::active::FEATURE));
    let mut inputs = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(root.join(file))
            .unwrap_or_else(|e| panic!("reading {file}: {e}"));
        for case in read_golden(&text).unwrap_or_else(|e| panic!("{file}: {e}")) {
            inputs.push((format!("{file}:{}", case.line), case.input, case.config));
        }
    }
    inputs
}

/// `crates/pg-difftest/inputs/recognizer.txt`'s statements, as `pg-difftest
/// check` reads them: `INPUT` lines and `#` comments, every major reading
/// the file and leaving out a line that sets what its scanner does not
/// have (decision D70). `(origin, sql, lex)`.
fn chosen_inputs() -> Vec<(String, String, LexConfig)> {
    let file = "crates/pg-difftest/inputs/recognizer.txt";
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text =
        std::fs::read_to_string(root.join(file)).unwrap_or_else(|e| panic!("reading {file}: {e}"));
    let mut inputs = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let quoted = line
            .strip_prefix("INPUT ")
            .unwrap_or_else(|| panic!("{file}:{}: expected INPUT", n + 1));
        let input = read_input_in_major(quoted).unwrap_or_else(|e| panic!("{file}:{}: {e}", n + 1));
        if let Some((sql, lex)) = input {
            inputs.push((format!("{file}:{}", n + 1), sql, lex));
        }
    }
    inputs
}

/// `crates/pg-difftest/inputs/modes.txt`'s statements: a parse mode, named
/// as pg-difftest's sentences name it, then what follows `INPUT ` on a line
/// of `recognizer.txt`. `(origin, mode, sql, lex)`.
fn mode_inputs() -> Vec<(String, RawParseMode, String, LexConfig)> {
    use RawParseMode::*;
    let file = "crates/pg-difftest/inputs/modes.txt";
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text =
        std::fs::read_to_string(root.join(file)).unwrap_or_else(|e| panic!("reading {file}: {e}"));
    let mut inputs = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let (name, quoted) = line
            .split_once(' ')
            .unwrap_or_else(|| panic!("{file}:{}: expected a mode and an input", n + 1));
        let mode = match name {
            "type_name" => TypeName,
            "plpgsql_expr" => PlpgsqlExpr,
            "plpgsql_assign1" => PlpgsqlAssign1,
            "plpgsql_assign2" => PlpgsqlAssign2,
            "plpgsql_assign3" => PlpgsqlAssign3,
            _ => panic!("{file}:{}: unknown parse mode {name:?}", n + 1),
        };
        let (sql, lex) = read_input(quoted).unwrap_or_else(|e| panic!("{file}:{}: {e}", n + 1));
        inputs.push((format!("{file}:{}", n + 1), mode, sql, lex));
    }
    inputs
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
fn parse_agrees_with_postgresql() {
    let started = Instant::now();
    let mut tally = Tally::default();
    let mut parser = Parser::new();
    for (origin, sql, lex) in golden_inputs() {
        tally.check(&mut parser, &origin, &sql, lex);
    }
    for (i, sql) in EXTRA.iter().enumerate() {
        tally.check(
            &mut parser,
            &format!("EXTRA[{i}]"),
            sql,
            LexConfig::default(),
        );
    }
    for (origin, sql, lex) in chosen_inputs() {
        tally.check(&mut parser, &origin, &sql, lex);
    }
    let scripts = regression_scripts();
    assert!(scripts.len() > 200, "{} regression scripts", scripts.len());
    for path in &scripts {
        let bytes = std::fs::read(path).expect("regression script");
        let script = String::from_utf8_lossy(&bytes);
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        for (line, sql) in split(&script) {
            let origin = format!("{name}:{line}");
            tally.check(&mut parser, &origin, &sql, LexConfig::default());
        }
    }
    let report = tally.report(started);
    eprintln!("{report}");
    for f in tally.failures.iter().take(40) {
        eprintln!("{f}\n");
    }
    assert!(tally.failures.is_empty(), "{report}");
    let select = &tally.classes["SELECTSTMT"];
    assert!(select.compared > 10_000, "{report}");
}

/// `raw_parser`'s other modes: what PL/pgSQL hands it (expressions and
/// assignment targets) and `typeStringToTypeName`'s type names, through
/// `parse_toplevel`'s other alternatives (gram.y L914-L953), which stash
/// their result in `parsetree`. Their trees are not RawStmts.
#[test]
fn other_parse_modes_agree_with_postgresql() {
    use RawParseMode::*;
    let inputs = [
        (TypeName, "int"),
        (TypeName, "setof pg_catalog.varchar(10)[]"),
        (TypeName, "timestamp(3) with time zone"),
        (TypeName, "interval day to second(2)"),
        (TypeName, "double precision ARRAY[4]"),
        (TypeName, "int; int"),
        (TypeName, "1"),
        (PlpgsqlExpr, "a + 1"),
        (
            PlpgsqlExpr,
            "DISTINCT a, b FROM t WHERE c GROUP BY 1 HAVING true ORDER BY 1 LIMIT 1",
        ),
        (PlpgsqlExpr, "x IS NULL AND y"),
        (PlpgsqlExpr, "a INTO b"),
        // An empty PLpgSQL_Expr: makeRawStmt($2, @2) with @2 = -1.
        (PlpgsqlExpr, ""),
        (PlpgsqlExpr, "  "),
        (PlpgsqlAssign1, "x := 1"),
        (PlpgsqlAssign1, "x[1] = f(y)"),
        (PlpgsqlAssign1, "x.y := 1"),
        (PlpgsqlAssign2, "r.f := (SELECT 1)"),
        (PlpgsqlAssign2, "$1 := 2"),
        (PlpgsqlAssign3, "a.b.c[2:3] := ARRAY[1, 2]"),
        (PlpgsqlAssign3, "a.b.c.d := 1"),
    ];
    let mut tally = Tally::default();
    let mut parser = Parser::new();
    for (i, (mode, sql)) in inputs.into_iter().enumerate() {
        let origin = format!("mode input {i}");
        tally.check_mode(&mut parser, &origin, sql, mode, LexConfig::default());
    }
    let chosen = mode_inputs();
    assert!(chosen.len() > 10, "{} inputs in modes.txt", chosen.len());
    for (origin, mode, sql, lex) in chosen {
        tally.check_mode(&mut parser, &origin, &sql, mode, lex);
    }
    assert!(tally.failures.is_empty(), "{}", tally.failures.join("\n"));
    assert!(
        tally.accepted >= 14 && tally.rejected >= 2,
        "{}",
        tally.report(Instant::now())
    );
}

/// The oracle cannot print a 1,000,000-term chain (54001, as
/// `crates/pg-oracle/tests/depth.rs` shows); the parse must still agree at
/// L0 and L3, and the tree is not comparable rather than different.
#[test]
fn a_tree_too_deep_for_the_oracle_to_print_is_not_comparable() {
    let mut tally = Tally::default();
    let mut parser = Parser::new();
    for terms in [1_000, 1_000_000] {
        let sql = format!("SELECT 1{}", " + 1".repeat(terms - 1));
        let origin = format!("{terms} terms");
        tally.check(&mut parser, &origin, &sql, LexConfig::default());
    }
    assert!(tally.failures.is_empty(), "{:?}", tally.failures);
    assert_eq!(tally.not_comparable, 1);
    assert_eq!(tally.classes["SELECTSTMT"].equal, 1);
}

/// AGENT.md open question 2, the parser's side. OptTempTableName's action
/// warns that GLOBAL is deprecated when it is reduced, with the token after
/// `t` as lookahead (gram.y L13165-L13180), and the 70-byte identifier
/// raises its truncation NOTICE when it is lexed. FROM needs no lookahead,
/// so the identifier after it is lexed after the reduction. WITH makes the
/// filter read one token further before it returns WITH (parser.c
/// L149-L151, L181-L184), so the NOTICE for that token comes first, and
/// then WITH is a syntax error. pg-oracle's
/// `the_filter_lexes_ahead_before_the_parser_reduces` pins PostgreSQL's
/// order; here `Parser::parse` gives the oracle's notices and error, and
/// the order is the one shown there.
#[test]
fn a_notice_from_the_filters_lookahead_comes_before_the_reduction() {
    let ident = "a".repeat(70);
    let mut tally = Tally::default();
    let mut parser = Parser::new();
    for (after, order) in [
        ("FROM", ["WARNING", "NOTICE"]),
        ("WITH", ["NOTICE", "WARNING"]),
    ] {
        let sql = format!("SELECT 1 INTO GLOBAL TEMP TABLE t {after} {ident}");
        tally.check(&mut parser, after, &sql, LexConfig::default());
        let notices = match parser.parse(&sql, &ParseOptions::default()) {
            Ok(out) => {
                let notices = out.notices.clone();
                parser.recycle(out);
                notices
            }
            Err(f) => {
                assert_eq!(f.error.message, "syntax error at or near \"WITH\"");
                f.notices
            }
        };
        let severities: Vec<&str> = notices.iter().map(Notice::severity_name).collect();
        assert_eq!(severities, order, "{sql}");
    }
    assert!(tally.failures.is_empty(), "{:?}", tally.failures);
    assert_eq!((tally.accepted, tally.rejected), (1, 1));
}

/// Split a psql script into statements, crudely: at a `;` outside quotes,
/// comments and parentheses. A backslash outside quotes starts a psql
/// meta-command, which runs to the end of its line and is dropped (`\g`
/// also ends the statement). After `COPY ... FROM stdin`, the data up to
/// `\.` is skipped. psql's handling of `BEGIN ATOMIC` bodies and of
/// variables is not reproduced; such statements come out in pieces, which
/// both sides reject. `pg-psql-split` is the faithful splitter, and
/// `pg-difftest check` runs over the corpus it cuts.
fn split(script: &str) -> Vec<(usize, String)> {
    let b = script.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80;
    let line_of = |at: usize| 1 + b[..at].iter().filter(|&&c| c == b'\n').count();
    let mut out = Vec::new();
    // The statement so far, without dropped meta-commands, and where the
    // part of it not yet copied starts.
    let mut cur = String::new();
    let mut start = 0;
    let mut depth = 0usize;
    let mut i = 0;
    let flush = |cur: &mut String, at: usize, out: &mut Vec<(usize, String)>| {
        let text = cur.trim();
        if !text.is_empty() {
            out.push((line_of(at), text.to_owned()));
        }
        cur.clear();
    };
    while i < b.len() {
        match b[i] {
            b'-' if b.get(i + 1) == Some(&b'-') => i = line_end(b, i),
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
                match after.iter().position(|&c| !ident(c)) {
                    Some(n) if after[n] == b'$' && (n == 0 || !after[0].is_ascii_digit()) => {
                        let tag = &b[i..i + n + 2];
                        let body = i + n + 2;
                        i = match b[body..].windows(tag.len()).position(|w| w == tag) {
                            Some(p) => body + p + tag.len(),
                            None => b.len(),
                        };
                    }
                    _ => i += 1,
                }
            }
            b'\\' => {
                cur.push_str(&script[start..i]);
                let end = line_end(b, i);
                let ends_statement = b[i..end].starts_with(b"\\g");
                i = end;
                start = i;
                if ends_statement {
                    flush(&mut cur, i, &mut out);
                    depth = 0;
                }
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
                cur.push_str(&script[start..i]);
                start = i;
                let lower = cur.trim_start().to_ascii_lowercase();
                let copy_in = lower.starts_with("copy") && lower.contains("from stdin");
                flush(&mut cur, i, &mut out);
                if copy_in {
                    // The rest of the line, then the data through `\.`.
                    while i < b.len() {
                        let end = line_end(b, i);
                        let data = &b[i..end];
                        i = (end + 1).min(b.len());
                        if data == b"\\." {
                            break;
                        }
                    }
                    start = i;
                }
            }
            _ => i += 1,
        }
    }
    cur.push_str(&script[start.min(b.len())..]);
    flush(&mut cur, b.len(), &mut out);
    out
}

/// The index of the newline that ends the line at `i`, or the end.
fn line_end(b: &[u8], i: usize) -> usize {
    b[i..]
        .iter()
        .position(|&c| c == b'\n')
        .map_or(b.len(), |p| i + p)
}

#[test]
fn split_is_crude_but_keeps_quotes_together() {
    let script = "SELECT ';' AS a, $$;$$, E'\\';', \"x;\" -- ;\n FROM t;\n\
                  \\set x 1\nCREATE RULE r AS ON INSERT TO t DO (SELECT 1; SELECT 2);\n\
                  /* ; /* ; */ */ SELECT 2 \\gset\nCOPY t FROM stdin;\n1;2\n\\.\nSELECT $1;";
    let texts: Vec<String> = split(script).into_iter().map(|(_, s)| s).collect();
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
}
