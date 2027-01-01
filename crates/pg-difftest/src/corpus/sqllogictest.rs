//! The SQL of a sqllogictest file, as DuckDB's test runner reads it
//! (TODO.md item 4, decision D127): the records of `test/sql/**/*.test`
//! in DuckDB's repository.
//!
//! The reader follows DuckDB's own, `SQLLogicParser` in
//! `test/sqlite/sqllogic_parser.cpp` and the loop of
//! `SQLLogicTestRunner::ExecuteScript` in
//! `test/sqlite/sqllogic_test_runner.cpp`, at the tag that
//! `external.tsv` pins:
//!
//! - A file is lines, each with every carriage return taken out
//!   (`HasLine`). A line that is empty, or starts with `#`, is blank or a
//!   comment (`EmptyOrComment`). No other line is: one of spaces is not
//!   empty.
//! - The runner skips blank and comment lines to the next command, a line
//!   of words separated by white space (`NextStatement`, `Tokenize`).
//!   `skipif` and `onlyif` lines are conditions on the command on the
//!   line after them.
//! - `statement ok`, `statement error`, `query I` and their kin start a
//!   record. Its SQL is the lines after the command, joined by newlines,
//!   up to a blank or comment line or a line `----`
//!   (`ExtractStatement`). After a statement's SQL, a `----` starts its
//!   expected error; a query's expected result always follows its SQL,
//!   after a `----` if there is one. Either runs to an empty line, and a
//!   line that starts with `#` is part of it
//!   (`ExtractExpectedError`, `ExtractExpectedResult`). The runner sends
//!   the SQL as one string.
//! - `loop`, `foreach`, `concurrentloop` and `concurrentforeach` start a
//!   block of records that the runner runs once for each value of a
//!   variable, put into the SQL where it writes `${name}`, and `endloop`
//!   ends it. Blocks nest.
//! - Every other command (`require`, `mode`, `load`, `restart`, `set`,
//!   `include` and the rest of `CommandToToken`'s) holds no SQL. An
//!   unknown one fails, as it fails the runner.
//!
//! Each record outside a loop is a block of [`Block`]s, which the corpus
//! splits as a script of its own. A record inside a loop is left out and
//! counted ([`Records::in_loops`]): its SQL holds the loop's placeholders,
//! and a text written once per value would be a guess at the runner's.
//! A record is taken whatever its conditions and `mode skip` say, and
//! whatever `require` needs: they are decided when the test runs. An
//! `include` is not followed, and the text that the runner puts in place
//! of `{TEST_DIR}` and its kin stays as written.

use super::Block;

/// What [`records`] finds in one file.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Records {
    /// The SQL of each record outside a loop, in order, each with the
    /// file's line on which each of its lines starts.
    pub blocks: Vec<Block>,
    /// The records inside a `loop`, `foreach`, `concurrentloop` or
    /// `concurrentforeach` block, left out.
    pub in_loops: usize,
}

/// The commands that start a block of records run once per value.
const LOOPS: [&[u8]; 4] = [b"loop", b"foreach", b"concurrentloop", b"concurrentforeach"];

/// The commands that hold no SQL, besides the loops and `endloop`
/// (`CommandToToken`).
const OTHERS: [&[u8]; 17] = [
    b"hash-threshold",
    b"halt",
    b"mode",
    b"set",
    b"reset",
    b"require",
    b"require-env",
    b"require-env-not",
    b"test-env",
    b"load",
    b"restart",
    b"reconnect",
    b"sleep",
    b"unzip",
    b"tags",
    b"continue",
    b"include",
];

/// `EmptyOrComment`.
fn blank_or_comment(line: &[u8]) -> bool {
    line.first().is_none_or(|&b| b == b'#')
}

/// `StringUtil::CharacterIsSpace`, which takes the vertical tab too.
fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')
}

/// The first word of a line (`Tokenize`), if it has one.
fn command(line: &[u8]) -> Option<&[u8]> {
    line.split(|&b| is_space(b)).find(|word| !word.is_empty())
}

/// The records of a sqllogictest file; or an error, with its line, for a
/// file that DuckDB's runner would refuse.
pub fn records(file: &[u8]) -> Result<Records, String> {
    // std::getline: a last line without a newline is a line, and the
    // newline at the end of the file starts none.
    let mut lines: Vec<Vec<u8>> = file
        .split(|&b| b == b'\n')
        .map(|line| line.iter().copied().filter(|&b| b != b'\r').collect())
        .collect();
    if file.last() == Some(&b'\n') {
        lines.pop();
    }
    let line = |i: usize| lines.get(i).map(Vec::as_slice);
    let number = |i: usize| u32::try_from(i + 1).unwrap_or(u32::MAX);
    let mut out = Records::default();
    let mut depth: usize = 0;
    let mut i = 0;
    let mut seen = false;
    loop {
        // NextStatement: after the first command, what is left of the
        // last one; then the blank and comment lines.
        if seen {
            while line(i).is_some_and(|l| !blank_or_comment(l)) {
                i += 1;
            }
        }
        seen = true;
        while line(i).is_some_and(blank_or_comment) {
            i += 1;
        }
        let Some(mut current) = line(i) else { break };
        let mut word =
            command(current).ok_or_else(|| format!("line {}: an empty command", number(i)))?;
        while word == b"skipif" || word == b"onlyif" {
            i += 1;
            current = line(i).ok_or_else(|| {
                format!("line {}: a condition with no command after it", number(i))
            })?;
            word =
                command(current).ok_or_else(|| format!("line {}: an empty command", number(i)))?;
        }
        match word {
            b"statement" | b"query" => {
                i += 1;
                let start = i;
                while line(i).is_some_and(|l| !blank_or_comment(l) && l != b"----") {
                    i += 1;
                }
                let sql = lines.get(start..i).unwrap_or_default();
                let expected = line(i) == Some(b"----".as_slice());
                if expected {
                    i += 1;
                }
                if expected || word == b"query" {
                    while line(i).is_some_and(|l| !l.is_empty()) {
                        i += 1;
                    }
                }
                if depth > 0 {
                    out.in_loops += 1;
                } else {
                    out.blocks.push(Block {
                        text: sql.join(&b'\n'),
                        lines: (start..start + sql.len()).map(number).collect(),
                    });
                }
            }
            b"endloop" => {
                depth = depth
                    .checked_sub(1)
                    .ok_or_else(|| format!("line {}: endloop outside a loop", number(i)))?;
                i += 1;
            }
            w if LOOPS.contains(&w) => {
                depth += 1;
                i += 1;
            }
            w if OTHERS.contains(&w) => i += 1,
            w => {
                return Err(format!(
                    "line {}: unknown command {:?}",
                    number(i),
                    String::from_utf8_lossy(w)
                ));
            }
        }
    }
    if depth > 0 {
        return Err(format!("a loop with no endloop by line {}", lines.len()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each record's SQL, as text, with its lines.
    fn sql(file: &str) -> Vec<(String, Vec<u32>)> {
        records(file.as_bytes())
            .expect("records")
            .blocks
            .into_iter()
            .map(|b| (String::from_utf8(b.text).expect("utf-8"), b.lines))
            .collect()
    }

    #[test]
    fn a_record_runs_to_a_blank_line_a_comment_or_its_expected_output() {
        let file = "\
# name: test/sql/x.test
# group: [x]

statement ok
CREATE TABLE t(i INTEGER);

statement error
SELECT
  nonsense
----
Binder Error

query I
SELECT 42
----
42

statement ok
SELECT 1
# a comment ends it
";
        assert_eq!(
            sql(file),
            [
                ("CREATE TABLE t(i INTEGER);".to_owned(), vec![5]),
                ("SELECT\n  nonsense".to_owned(), vec![8, 9]),
                ("SELECT 42".to_owned(), vec![14]),
                ("SELECT 1".to_owned(), vec![19]),
            ]
        );
    }

    #[test]
    fn a_querys_result_runs_to_an_empty_line_comments_included() {
        // The runner reads a result to an empty line, so a line of the
        // result that starts with `#` is no comment, and no command
        // follows until the empty line.
        let file = "\
query I
SELECT '# one'
----
# one
statement ok
two

statement ok
SELECT 2
";
        assert_eq!(
            sql(file),
            [
                ("SELECT '# one'".to_owned(), vec![2]),
                ("SELECT 2".to_owned(), vec![9])
            ]
        );
        // A query's result follows its SQL even without a `----`.
        let bare = "query I\nSELECT 1\n# the result\n1\n\nquery I\nSELECT 2\n";
        assert_eq!(sql(bare).len(), 2);
        // A statement without an expected error has none to skip: the
        // comment ends it, and the next command may follow at once.
        let statement = "statement ok\nSELECT 1\n# note\nstatement ok\nSELECT 2\n";
        assert_eq!(sql(statement).len(), 2);
    }

    #[test]
    fn a_line_of_spaces_is_sql_and_carriage_returns_go() {
        let file = "statement ok\r\nSELECT\r\n   \r\n1;\r\n\r\nquery I\r\nSELECT 'a\rb'";
        assert_eq!(
            sql(file),
            [
                ("SELECT\n   \n1;".to_owned(), vec![2, 3, 4]),
                ("SELECT 'ab'".to_owned(), vec![7]),
            ]
        );
    }

    #[test]
    fn records_inside_loops_are_counted_and_left_out() {
        let file = "\
require parquet

loop i 0 3

statement ok
INSERT INTO t VALUES (${i});

foreach type integer bigint

query I
SELECT ${i}::${type}
----
1

endloop

endloop

concurrentloop t 0 2

onlyif t=0
statement ok
SELECT 1

endloop

mode skip

skipif duckdb
statement ok
SELECT 'taken'

mode unskip
";
        let found = records(file.as_bytes()).expect("records");
        assert_eq!(found.in_loops, 3);
        assert_eq!(found.blocks.len(), 1);
        assert_eq!(found.blocks[0].text, b"SELECT 'taken'");
        assert_eq!(found.blocks[0].lines, [31]);
    }

    #[test]
    fn a_file_the_runner_refuses_is_an_error_with_its_line() {
        let error = |text: &str| records(text.as_bytes()).expect_err(text);
        assert!(
            error("statement ok\nSELECT 1\n\nselect 2\n")
                .contains("line 4: unknown command \"select\"")
        );
        assert!(error("endloop\n").contains("line 1: endloop outside a loop"));
        assert!(error("loop i 0 2\n\nstatement ok\nSELECT 1\n").contains("no endloop"));
        assert!(error("onlyif x=1\n").contains("line 2: a condition with no command"));
        assert!(error("  \n").contains("line 1: an empty command"));
    }

    #[test]
    fn the_first_line_can_be_a_command_and_a_command_can_end_a_file() {
        assert_eq!(
            sql("statement ok\nSELECT 1"),
            [("SELECT 1".to_owned(), vec![2])]
        );
        // The rest of a command's line, and lines after it up to a blank
        // one, are the runner's to skip.
        let file = "require icu\nstray words\n\nstatement ok\nSELECT 2\n";
        assert_eq!(sql(file), [("SELECT 2".to_owned(), vec![5])]);
    }

    #[test]
    fn an_empty_record_is_an_empty_block() {
        let found = records(b"query I\n----\n1\n").expect("records");
        assert_eq!(found.blocks, [Block::default()]);
        assert_eq!(records(b"").expect("records"), Records::default());
    }
}
