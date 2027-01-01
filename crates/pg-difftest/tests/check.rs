//! Milestone M3's gate: `Parser::parse` against the oracle's `raw_parser`
//! at L0-L3 and in the notices (`pg-difftest check`), class by class, on
//! a psql script, on the golden inputs, `inputs/recognizer.txt` and the
//! sentences for every rule, on `inputs/accepted.txt`, and on the
//! regression corpus, which must
//! also be the one its baseline was recorded on.
//!
//! The full run, `check`'s sets with the depth inputs and the sentences
//! for every action, takes about 18 s in a release build:
//! `cargo run --release -p pg-difftest --features oracle -- check`.
//!
//! `cargo test -p pg-difftest --features oracle --test check`

#![cfg(feature = "oracle")]

use std::path::Path;
use std::process::Command;

/// Run `check` with `args`: whether it succeeded, and what it printed.
fn check(args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_pg-difftest"))
        .arg("check")
        .args(args)
        .output()
        .expect("run pg-difftest");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

/// The counts of the row `name` of the first table that has one.
fn row<'a>(out: &'a str, name: &str) -> Vec<&'a str> {
    let line = out
        .lines()
        .find(|l| l.split_whitespace().next() == Some(name))
        .unwrap_or_else(|| panic!("no row {name}:\n{out}"));
    line.split_whitespace().skip(1).collect()
}

#[test]
fn a_script_is_counted_class_by_class() {
    let script = Path::new(env!("CARGO_TARGET_TMPDIR")).join("check-classes.sql");
    std::fs::write(
        &script,
        "SELECT 1;\n\
         SELECT 1 +;\n\
         INSERT INTO t VALUES (1);\n\
         WITH x AS (SELECT 1) SELECT * FROM x;\n\
         CREATE TABLE t (a int);\n\
         CREATE VIEW v AS SELECT 1;\n\
         GRANT SELECT ON t TO u;\n\
         SELECT '{}'::json IS JSON;\n",
    )
    .expect("write the script");
    let script = script.to_str().expect("a UTF-8 path");
    let (ok, out) = check(&[script]);
    assert!(ok, "{out}");
    // statements, accepted and rejected by both, differences at L0-L3
    // and in the notices, not comparable, panicked, trees our tree code
    // got wrong (TODO.md item 27), known, failing
    let zeros = ["0"; 10];
    let counts = |statements, accepted, rejected| {
        let mut row = vec![statements, accepted, rejected];
        row.extend(zeros);
        row
    };
    assert_eq!(row(&out, "select"), counts("2", "1", "1"));
    for class in [
        "dml",
        "merge_with",
        "table_ddl",
        "other_ddl",
        "utility",
        "json_xml",
    ] {
        assert_eq!(row(&out, class), counts("1", "1", "0"), "{class}");
    }
    assert_eq!(row(&out, "all"), counts("8", "7", "1"));
    assert!(
        out.contains("(a partial run: stale entries are not checked)"),
        "{out}"
    );

    // One class: the others leave every table.
    let (ok, out) = check(&["--class", "json_xml", script]);
    assert!(ok, "{out}");
    assert!(!out.contains("\nselect "), "{out}");
    assert_eq!(row(&out, "all"), counts("1", "1", "0"));
}

#[test]
fn the_golden_inputs_and_a_sentence_per_rule_agree() {
    let (ok, out) = check(&["--golden", "--inputs", "--sentences", "rules"]);
    assert!(ok, "{out}");
    assert!(
        out.contains("; 0 failing, 0 panicked, 0 with trees our tree code got wrong"),
        "{out}"
    );
    // The same with a reused parser on each thread (TODO.md item 7).
    let (ok, out) = check(&["--golden", "--inputs", "--sentences", "rules", "--reuse"]);
    assert!(ok, "{out}");
    assert!(
        out.contains(
            ", a reused Parser on each thread; 0 failing, 0 panicked, 0 with trees our tree \
             code got wrong"
        ),
        "{out}"
    );
}

/// `inputs/accepted.txt` is there for statements that PostgreSQL accepts:
/// all of them in 19, and all but one in 18, as the file says.
#[test]
fn postgresql_accepts_the_statements_written_by_hand() {
    let (ok, out) = check(&["--sentences", "accepted"]);
    assert!(ok, "{out}");
    let file = include_str!("../inputs/accepted.txt");
    let statements = file.lines().filter(|l| l.starts_with("INPUT ")).count();
    let rejected = usize::from(cfg!(feature = "pg18"));
    let counts = [statements, statements - rejected, rejected].map(|n| n.to_string());
    assert_eq!(row(&out, "sentences-accepted")[..3], counts, "{out}");
}

/// The regression corpus's statements, and how many the oracle accepts
/// (the baseline's counts).
#[cfg(feature = "pg18")]
const CORPUS: [&str; 2] = ["51936", "51595"];
#[cfg(all(feature = "pg19", not(feature = "pg18")))]
const CORPUS: [&str; 2] = ["55130", "54775"];

#[test]
fn the_corpus_agrees_and_is_the_baselines() {
    let (ok, out) = check(&["--corpus"]);
    assert!(ok, "{out}");
    let feature = pg_grammar_tables::active::FEATURE;
    assert!(
        out.contains(&format!(
            "baseline: the corpus and the oracle's outcomes on it are those of \
             crates/pg-difftest/baselines/{feature}-regress.tsv"
        )),
        "{out}"
    );
    assert_eq!(row(&out, "corpus")[..2], CORPUS, "{out}");
}

/// The statements and accepted of each corpus of `--corpus-set`, as its
/// baseline counts them (TODO.md items 1 and 4).
#[cfg(feature = "pg18")]
const CORPUS_SETS: [(&str, [&str; 2]); 9] = [
    ("contrib", ["10497", "10431"]),
    ("pl", ["2476", "2476"]),
    ("modules", ["2579", "2531"]),
    ("isolation", ["2522", "2522"]),
    ("docs", ["5526", "2300"]),
    ("ext-pgvector", ["983", "983"]),
    ("ext-duckdb", ["74694", "54687"]),
    ("ext-duckdb-tpc", ["121", "121"]),
    ("ext-turso", ["56774", "56739"]),
];
#[cfg(all(feature = "pg19", not(feature = "pg18")))]
const CORPUS_SETS: [(&str, [&str; 2]); 9] = [
    ("contrib", ["11756", "11679"]),
    ("pl", ["2503", "2503"]),
    ("modules", ["2938", "2881"]),
    ("isolation", ["2695", "2695"]),
    ("docs", ["5653", "2359"]),
    ("ext-pgvector", ["983", "983"]),
    ("ext-duckdb", ["74694", "54787"]),
    ("ext-duckdb-tpc", ["121", "121"]),
    ("ext-turso", ["56774", "56739"]),
];

#[test]
fn the_other_corpora_agree_and_are_their_baselines() {
    let mut args = Vec::new();
    for (set, _) in CORPUS_SETS {
        args.extend(["--corpus-set", set]);
    }
    let (ok, out) = check(&args);
    assert!(ok, "{out}");
    let feature = pg_grammar_tables::active::FEATURE;
    for (set, counts) in CORPUS_SETS {
        assert!(
            out.contains(&format!(
                "baseline: the corpus and the oracle's outcomes on it are those of \
                 crates/pg-difftest/baselines/{feature}-{set}.tsv"
            )),
            "{out}"
        );
        assert_eq!(row(&out, &format!("corpus-{set}"))[..2], counts, "{out}");
    }
    // The regression corpus is not read unless named.
    assert!(
        !out.lines()
            .any(|l| l.split_whitespace().next() == Some("corpus")),
        "{out}"
    );
}
