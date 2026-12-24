//! Splitting behaviour, confirmed against psql itself.
//!
//! Each script below was run through psql 18.7 (REL_18_7) the way
//! pg_regress runs a test (`psql -X -a -q -v HIDE_TABLEAM=on
//! -v HIDE_TOAST_COMPRESSION=on < script`, pg_regress_main.c L74-L81),
//! against a server started with `log_statement = all` and
//! `log_min_duration_statement = 0`. The expected texts are what the server
//! logged, in order: `statement: ...` for the simple protocol, the `query`
//! of the ERROR for text the server could not parse. The crate docs
//! describe the same check over the whole regression suite.

use pg_psql_split::{Note, SplitOptions, Submission, split};

fn sql(script: &str) -> Vec<String> {
    split(script, &SplitOptions::default())
        .into_iter()
        .filter_map(|s| match s {
            Submission::Sql { text, .. } => Some(text),
            _ => None,
        })
        .collect()
}

#[test]
fn semicolons_inside_quotes_and_dollar_quotes_do_not_split() {
    assert_eq!(
        sql("SELECT ';'; SELECT $$;$$;\n"),
        ["SELECT ';';", "SELECT $$;$$;"]
    );
}

#[test]
fn backslash_semicolon_joins_statements() {
    // `\;` keeps accumulating: one submission containing both statements,
    // with a plain `;` where the script had `\;` (psqlscan.l L696-L709).
    assert_eq!(sql("SELECT 1\\; SELECT 2;\n"), ["SELECT 1; SELECT 2;"]);
}

#[test]
fn begin_atomic_bodies_are_not_split() {
    let script =
        "CREATE FUNCTION f() RETURNS int LANGUAGE sql BEGIN ATOMIC SELECT 1; SELECT 2; END;\n";
    assert_eq!(sql(script), [script.trim_end()]);
}

#[test]
fn case_inside_begin_atomic_does_not_end_the_body() {
    // psqlscan.l L1077-L1097: CASE ... END nests inside BEGIN ... END.
    let script = "CREATE FUNCTION g(x int) RETURNS int LANGUAGE sql\n\
                  BEGIN ATOMIC\n  SELECT CASE WHEN x > 0 THEN 1 ELSE 0 END;\nEND;\n\
                  CREATE OR REPLACE PROCEDURE p() LANGUAGE sql BEGIN ATOMIC SELECT 1; END;\n\
                  SELECT g(1);\n";
    assert_eq!(
        sql(script),
        [
            "CREATE FUNCTION g(x int) RETURNS int LANGUAGE sql\nBEGIN ATOMIC\n  SELECT CASE WHEN x > 0 THEN 1 ELSE 0 END;\nEND;",
            "CREATE OR REPLACE PROCEDURE p() LANGUAGE sql BEGIN ATOMIC SELECT 1; END;",
            "SELECT g(1);",
        ]
    );
}

#[test]
fn variables_are_interpolated_outside_quotes_only() {
    // An unset variable stays as written, and the server then rejects it.
    let script = "\\set x 5\n\\set s 'it''s'\n\
                  SELECT :x, :'s', :\"s\", :{?x}, :{?nope}, ':x', \":x\", $$:x$$;\n\
                  \\unset x\nSELECT :x;\nSELECT 1 AS \"a:b\";\n";
    assert_eq!(
        sql(script),
        [
            "SELECT 5, 'it''s', \"it's\", TRUE, FALSE, ':x', \":x\", $$:x$$;",
            "SELECT :x;",
            "SELECT 1 AS \"a:b\";",
        ]
    );
}

#[test]
fn backslash_g_sends_the_buffer_or_the_previous_query() {
    // `\g` on an empty buffer sends the previous query again; `\r` empties
    // the buffer (`exec_command_g`, `copy_previous_query` and
    // `exec_command_reset`: command.c L1740-L1794, L3860-L3869,
    // L2768-L2781).
    let script =
        "SELECT 1 \\g\n\\g\nSELECT 2 \\gx\nSELECT 3 \\; SELECT 4 \\g\nSELECT 5\n\\r\nSELECT 6;\n";
    assert_eq!(
        sql(script),
        [
            "SELECT 1 ",
            "SELECT 1 ",
            "SELECT 2 ",
            "SELECT 3 ; SELECT 4 ",
            "SELECT 6;"
        ]
    );
}

#[test]
fn copy_data_is_not_sql() {
    // Every COPY ... FROM STDIN of a submission reads data up to `\.`,
    // including one joined by `\;`; `\copy` builds its own COPY (copy.c).
    let script = "CREATE TEMP TABLE t (a int, b text);\n\
                  COPY t FROM STDIN;\n1\tone\n2\ttwo;still data\n\\.\n\
                  COPY t FROM STDIN \\; SELECT count(*) FROM t;\n3\tthree\n\\.\n\
                  \\copy t from stdin\n4\tfour\n\\.\n\
                  \\copy t to stdout\n\
                  SELECT * FROM t ORDER BY a;\n";
    assert_eq!(
        sql(script),
        [
            "CREATE TEMP TABLE t (a int, b text);",
            "COPY t FROM STDIN;",
            "COPY t FROM STDIN ; SELECT count(*) FROM t;",
            "COPY  t FROM STDIN ",
            "COPY  t TO STDOUT ",
            "SELECT * FROM t ORDER BY a;",
        ]
    );
}

#[test]
fn a_nul_in_copy_data_joins_its_line_with_the_next() {
    // `handleCopyIn` measures what each fgets read with strlen (copy.c
    // L620-L660): a NUL hides the rest of its line and the newline, so a \.
    // on the next line does not end the data.
    assert_eq!(
        sql("COPY t FROM STDIN;\nab\0c\n\\.\nSELECT 1;\n\\.\nSELECT 2;\n"),
        ["COPY t FROM STDIN;", "SELECT 2;"]
    );
    // the line after it has a newline of its own
    assert_eq!(
        sql("COPY t FROM STDIN;\nab\0c\nd\n\\.\nSELECT 1;\n"),
        ["COPY t FROM STDIN;", "SELECT 1;"]
    );
    // a NUL first in its line leaves the buffer as it was, with the newline
    // of the line before at its end
    assert_eq!(
        sql("COPY t FROM STDIN;\nab\n\0c\n\\.\nSELECT 1;\n"),
        ["COPY t FROM STDIN;", "SELECT 1;"]
    );
    // An fgets reads what its buffer of 8 KB has room for: of a longer line,
    // the NUL hides only the rest of its piece.
    let x = "x".repeat(9000);
    assert_eq!(
        sql(&format!("COPY t FROM STDIN;\na\0{x}\n\\.\nSELECT 1;\n")),
        ["COPY t FROM STDIN;", "SELECT 1;"]
    );
}

#[test]
fn inactive_branches_send_nothing_and_drop_their_text() {
    // Text read inside an inactive branch is discarded at its end
    // (command.c L3834-L3848, `discard_query_text`).
    let script = "\\if false\nSELECT 'skipped';\n\\elif true\nSELECT 'taken';\n\\else\nSELECT 'not taken';\n\\endif\n\
                  \\if true\n  \\if false\n    SELECT 'inner skipped';\n  \\endif\n  SELECT 'outer taken';\n\\endif\n\
                  SELECT 1 +\n\\if false\n2 +\n\\endif\n3;\n";
    assert_eq!(
        sql(script),
        ["SELECT 'taken';", "SELECT 'outer taken';", "SELECT 1 +\n3;"]
    );
}

#[test]
fn standard_conforming_strings_decides_where_a_string_ends() {
    // psql reads the setting from the server at each line (mainloop.c
    // L382, common.c L2641-L2655) and lexes quotes by it (psqlscan.l
    // L480-L486).
    let script = "SET standard_conforming_strings = off;\nSELECT 'a\\';b';\nSELECT E'c\\';d';\n\
                  RESET standard_conforming_strings;\nSELECT 'e\\';\nSELECT 'f';\n";
    assert_eq!(
        sql(script),
        [
            "SET standard_conforming_strings = off;",
            "SELECT 'a\\';b';",
            "SELECT E'c\\';d';",
            "RESET standard_conforming_strings;",
            "SELECT 'e\\';",
            "SELECT 'f';",
        ]
    );
}

#[test]
fn comments_hide_semicolons() {
    // A comment on an empty buffer is not sent (psqlscan.l L406-L416).
    let script = "SELECT 1 /* ; /* nested ; */ still ; */ + 1;\nSELECT 2 -- ; comment\n;\n-- only a comment;\nSELECT 3;\n";
    assert_eq!(
        sql(script),
        [
            "SELECT 1 /* ; /* nested ; */ still ; */ + 1;",
            "SELECT 2 -- ; comment\n;",
            "SELECT 3;"
        ]
    );
}

#[test]
fn a_meta_command_line_inside_a_statement_drops_its_newline() {
    // mainloop.c L476-L488: the newline added before a line that held only
    // a backslash command is removed again.
    let script = "SELECT 'x'\n\\echo inside\n;\nSELECT 'y' \\echo also\n;\n";
    assert_eq!(sql(script), ["SELECT 'x'\n;", "SELECT 'y' \n;"]);
}

#[test]
fn gset_values_are_not_invented() {
    // A real run sent `SELECT 7, 'v';` and `SELECT 1;`: the values come
    // from the server. The splitter keeps the references and says so.
    let script = "SELECT 7 AS seven, 'v' AS vee \\gset p_\nSELECT :p_seven, :'p_vee';\n\
                  SELECT 1 AS one \\gset\nSELECT :one;\n";
    let out = split(script, &SplitOptions::default());
    let sent: Vec<(&str, &[Note])> = out
        .iter()
        .filter_map(|s| match s {
            Submission::Sql { text, notes, .. } => Some((text.as_str(), notes.as_slice())),
            _ => None,
        })
        .collect();
    assert_eq!(
        sent,
        [
            ("SELECT 7 AS seven, 'v' AS vee ", &[][..]),
            (
                "SELECT :p_seven, :'p_vee';",
                &[
                    Note::UnknownValue("p_seven".into()),
                    Note::UnknownValue("p_vee".into())
                ][..]
            ),
            ("SELECT 1 AS one ", &[][..]),
            ("SELECT :one;", &[Note::UnknownValue("one".into())][..]),
        ]
    );
}
