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
    sql_with(script, &SplitOptions::default())
}

fn sql_with(script: &str, opts: &SplitOptions) -> Vec<String> {
    split(script, opts)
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

#[test]
fn some_pipeline_commands_fail() {
    // libpq refuses a Sync outside a pipeline, and \flush always fails: psql
    // takes the 0 that PQflush gives when it works for a failure (common.c
    // L1656-L1674, L1722-L1735).
    for script in [
        "\\set ON_ERROR_STOP on\n\\syncpipeline\nSELECT 1;\n",
        "\\set ON_ERROR_STOP on\n\\startpipeline\n\\flush\nSELECT 1;\n",
    ] {
        assert!(sql(script).is_empty(), "{script}");
    }
    // so it reads no COPY data then
    assert_eq!(
        sql("COPY t FROM STDIN \\flush\nSELECT 1;\n\\.\nSELECT 2;\n"),
        ["SELECT 1;", "SELECT 2;"]
    );
}

#[test]
fn in_a_pipeline_psql_learns_of_a_setting_late() {
    // psql sets ENCODING when it connects (`SyncVariables`).
    let opts = SplitOptions {
        variables: vec![("ENCODING".to_string(), "UTF8".to_string())],
        ..SplitOptions::default()
    };
    // The server reports a changed setting with the result of the next Sync,
    // and psql goes by the old one until it reads that.
    assert_eq!(
        sql_with(
            "\\startpipeline\nSET client_encoding = latin1;\nSELECT :'ENCODING';\n\
             \\endpipeline\nSELECT :'ENCODING';\n",
            &opts
        ),
        [
            "SET client_encoding = latin1;",
            "SELECT 'UTF8';",
            "SELECT 'LATIN1';"
        ]
    );
    // libpq has parsed it once psql has read the result before the Sync's
    // (`PrintNotifications`, common.c L1302): the scanner goes by it at once,
    // ENCODING from the next query on (L1292-L1300).
    assert_eq!(
        sql(
            "\\startpipeline\nSET standard_conforming_strings = off;\n\\syncpipeline\n\
             \\getresults 1\nSELECT 'a\\'b';\n\\endpipeline\nSELECT 2;\n"
        ),
        [
            "SET standard_conforming_strings = off;",
            "SELECT 'a\\'b';",
            "SELECT 2;"
        ]
    );
    assert_eq!(
        sql_with(
            "\\startpipeline\nSET client_encoding = latin1;\n\\syncpipeline\n\
             \\getresults 1\nSELECT 1, :'ENCODING';\nSELECT 2, :'ENCODING';\n\\endpipeline\n",
            &opts
        ),
        [
            "SET client_encoding = latin1;",
            "SELECT 1, 'UTF8';",
            "SELECT 2, 'LATIN1';"
        ]
    );
    // \encoding needs PQexec, which libpq refuses in a pipeline
    assert_eq!(
        sql_with(
            "\\startpipeline\n\\encoding latin1\n\\endpipeline\nSELECT :'ENCODING';\n",
            &opts
        ),
        ["SELECT 'UTF8';"]
    );
}

#[test]
fn a_copy_that_psql_did_not_count_ends_the_script() {
    // `\\copy` tells SendQuery how many `COPY ... FROM STDIN` it sends, its
    // own, and psql exits when the server starts another (common.c
    // L2001-L2012).
    for (command, sent) in [
        (
            "\\copy t from f ;COPY t FROM STDIN",
            "COPY  t FROM STDIN ;COPY t FROM STDIN",
        ),
        (
            "\\copy (SELECT 1) to stdout ;COPY t FROM STDIN",
            "COPY  ( SELECT 1 ) TO STDOUT ;COPY t FROM STDIN",
        ),
    ] {
        assert_eq!(sql(&format!("{command}\n1\n\\.\nSELECT 1;\n")), [sent]);
    }
    // One that gives data does not need a count, a file no data, and the
    // server runs nothing of a text that ends inside a quote.
    for rest in [
        ";COPY t TO STDOUT",
        ";COPY t FROM '/dev/null'",
        ";COPY t FROM STDIN 'a",
        // psql's scanner counts the COPY before it again at an empty statement
        ";;",
    ] {
        assert_eq!(
            sql(&format!("\\copy t from f {rest}\nSELECT 1;\n")),
            [&format!("COPY  t FROM STDIN {rest}"), "SELECT 1;"]
        );
    }
    // Nor does it run two statements in the extended protocol, or one that
    // \parse prepares. (psql counts no COPY in the second text: x is set by
    // then, and leaves a bracket open.)
    assert_eq!(
        sql("\\bind \\copy t from f ;COPY t FROM STDIN\nSELECT 1;\n"),
        ["COPY  t FROM STDIN ;COPY t FROM STDIN", "SELECT 1;"]
    );
    let copy = "COPY t FROM STDIN WHERE a[1:x] IS NULL";
    assert_eq!(
        sql(&format!("{copy}\\set x (\\parse s\nSELECT 1;\n")),
        [copy, "SELECT 1;"]
    );
    assert_eq!(sql(&format!("{copy}\\set x (\\g\nSELECT 1;\n")), [copy]);
}

#[test]
fn a_variable_is_put_into_a_query_once() {
    // x is not set when psql reads the query, so the server gets `:x`, and
    // psql puts it in later only to count (common.c L1792-L1827).
    let opts = SplitOptions {
        variables: vec![("ENCODING".to_string(), "UTF8".to_string())],
        ..SplitOptions::default()
    };
    assert_eq!(
        sql_with(
            "SELECT a[1:x] FROM t\\set x '];SET client_encoding = latin1;SELECT a[1' \\g\n\
             SELECT :'ENCODING';\n",
            &opts
        ),
        ["SELECT a[1:x] FROM t", "SELECT 'UTF8';"]
    );
}

#[test]
fn a_copy_in_a_pipeline_ends_psql() {
    // psql exits when it reads the COPY's result (common.c L1940-L1967).
    assert_eq!(
        sql("\\startpipeline\nCOPY t FROM STDIN;\n\\endpipeline\nSELECT 1;\n"),
        ["COPY t FROM STDIN;"]
    );
    // one from or to a file has no such result
    let copy = "COPY (SELECT a AS stdin FROM u) TO '/dev/null';";
    assert_eq!(
        sql(&format!(
            "\\startpipeline\n{copy}\n\\endpipeline\nSELECT 1;\n"
        )),
        [copy, "SELECT 1;"]
    );
}
