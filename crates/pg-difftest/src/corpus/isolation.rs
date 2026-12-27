//! The SQL blocks of an isolation test's spec, as the isolation tester's
//! own scanner cuts them (`src/test/isolation/specscanner.l` at the pin;
//! TODO.md item 1, decision D115).
//!
//! A spec is a list of `setup`, `teardown`, `session`, `step` and
//! `permutation` lines, and every `{ ... }` in it is the SQL of a
//! `setup`, `teardown` or `step` (specparse.y L97-L153): the tester sends
//! each block as one string, with `PQexec` or `PQsendQuery`
//! (isolationtester.c L537-L731). The scanner has three states, which
//! [`blocks`] follows rule for rule (specscanner.l L49-L144; PostgreSQL
//! 19's differs only in its copyright line):
//!
//! ```text
//! INITIAL  "{" {space}*   -> sql     a block starts; the spaces after "{" are dropped
//!          "\""           -> qident  a quoted identifier, such as a step's name
//!          "#" ...        a comment, to the end of the line
//!          identifiers, keywords, digits, "," "(" ")" "*", spaces and newlines
//!          anything else  "syntax error at line N: unexpected character \"c\""
//! qident   "\"\""         a quote; "\"" ends it; a newline or the end is an error
//! sql      {space}* "}"   -> INITIAL, the spaces before "}" dropped
//!          any other byte is the block's, newlines too; the end is an error
//! ```
//!
//! `{space}` is `[ \t\r\f]`, without the newline, so a block keeps the
//! newline after `{` and the one before `}`. The first `}` ends a block
//! wherever it is, inside a string literal too: the specs at the pins
//! have none there, and a spec that did would not run.

use super::Block;

/// specscanner.l's `{space}`.
fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\x0c')
}

/// specscanner.l's `{ident_start}` and `{ident_cont}`.
fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

fn is_ident_cont(b: u8) -> bool {
    is_ident_start(b) || b.is_ascii_digit() || b == b'$'
}

/// The SQL blocks of a spec, in order, each with the line of the spec on
/// which each of its lines starts; or the scanner's error, with its line,
/// for a spec that the tester would refuse.
pub fn blocks(spec: &[u8]) -> Result<Vec<Block>, String> {
    let mut out = Vec::new();
    let mut line: u32 = 1;
    let mut i = 0;
    while let Some(&b) = spec.get(i) {
        match b {
            b'\n' => {
                line += 1;
                i += 1;
            }
            b'#' => {
                // {comment}: "#" {non_newline}*, where {non_newline} is
                // [^\n\r].
                while spec.get(i).is_some_and(|&c| c != b'\n' && c != b'\r') {
                    i += 1;
                }
            }
            b'"' => {
                i += 1;
                loop {
                    match spec.get(i) {
                        Some(b'"') if spec.get(i + 1) == Some(&b'"') => i += 2,
                        Some(b'"') => {
                            i += 1;
                            break;
                        }
                        Some(b'\n') => {
                            return Err(format!(
                                "unexpected newline in quoted identifier at line {line}"
                            ));
                        }
                        Some(_) => i += 1,
                        None => {
                            return Err(format!("unterminated quoted identifier at line {line}"));
                        }
                    }
                }
            }
            b'{' => {
                i += 1;
                while spec.get(i).copied().is_some_and(is_space) {
                    i += 1;
                }
                let mut block = Block {
                    text: Vec::new(),
                    lines: vec![line],
                };
                loop {
                    // <sql>{space}*"}": the longest match, so spaces
                    // followed by "}" end the block, and spaces followed by
                    // anything else are the block's, one at a time.
                    let mut j = i;
                    while spec.get(j).copied().is_some_and(is_space) {
                        j += 1;
                    }
                    match spec.get(j) {
                        Some(b'}') => {
                            i = j + 1;
                            break;
                        }
                        _ if j > i => {
                            block
                                .text
                                .extend_from_slice(spec.get(i..j).unwrap_or_default());
                            i = j;
                        }
                        Some(&c) => {
                            block.text.push(c);
                            i += 1;
                            if c == b'\n' {
                                line += 1;
                                block.lines.push(line);
                            }
                        }
                        None => return Err(format!("unterminated sql block at line {line}")),
                    }
                }
                out.push(block);
            }
            b',' | b'(' | b')' | b'*' => i += 1,
            _ if is_space(b) => i += 1,
            _ if b.is_ascii_digit() => {
                while spec.get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1;
                }
            }
            _ if is_ident_start(b) => {
                while spec.get(i).copied().is_some_and(is_ident_cont) {
                    i += 1;
                }
            }
            _ => {
                // specscanner.l L140-L144, with its message: any byte
                // from 0x80 up starts an identifier, so this one is ASCII.
                return Err(format!(
                    "syntax error at line {line}: unexpected character \"{}\"",
                    char::from(b)
                ));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(spec: &str) -> Vec<(String, Vec<u32>)> {
        blocks(spec.as_bytes())
            .expect("a spec")
            .into_iter()
            .map(|b| (String::from_utf8(b.text).expect("UTF-8"), b.lines))
            .collect()
    }

    #[test]
    fn every_block_is_cut_out_with_its_lines() {
        let spec = "# a comment { not a block }\n\
                    setup\n\
                    {\n  CREATE TABLE t (a int);\n}\n\
                    \n\
                    teardown { DROP TABLE t; }\n\
                    session s1\n\
                    setup\t{ BEGIN; }\n\
                    step \"s1 a\"\t{ UPDATE t SET a = 1; }\n\
                    step s1b { SELECT 1;\n    SELECT 2; }\n\
                    permutation \"s1 a\" s1b(*) s1b(s1a, 2)\n";
        assert_eq!(
            texts(spec),
            [
                ("\n  CREATE TABLE t (a int);\n".to_owned(), vec![3, 4, 5]),
                ("DROP TABLE t;".to_owned(), vec![7]),
                ("BEGIN;".to_owned(), vec![9]),
                ("UPDATE t SET a = 1;".to_owned(), vec![10]),
                ("SELECT 1;\n    SELECT 2;".to_owned(), vec![11, 12]),
            ]
        );
    }

    #[test]
    fn only_spaces_before_the_brace_are_trimmed() {
        // {space} is [ \t\r\f]: the newline before the spaces stays, and
        // spaces that a "}" does not follow are the block's.
        assert_eq!(
            texts("step a {\t SELECT  1 \t\n \t}"),
            [("SELECT  1 \t\n".to_owned(), vec![1, 2])]
        );
        assert_eq!(texts("step a {}"), [(String::new(), vec![1])]);
    }

    #[test]
    fn the_first_closing_brace_ends_a_block() {
        // As in the tester: a "}" inside a literal ends the block, and what
        // follows it is read as the spec's own text, where a quote is an
        // error.
        assert_eq!(
            blocks(b"step a { SELECT '{1,2}'::int[]; }")
                .err()
                .as_deref(),
            Some("syntax error at line 1: unexpected character \"'\"")
        );
        assert_eq!(
            texts("step a { SELECT 1 } step b {SELECT 2}"),
            [
                ("SELECT 1".to_owned(), vec![1]),
                ("SELECT 2".to_owned(), vec![1])
            ]
        );
    }

    #[test]
    fn quoted_identifiers_and_comments_hide_braces() {
        assert_eq!(
            texts("step \"a { \"\" }\" # {\n{ SELECT 1; }"),
            [("SELECT 1;".to_owned(), vec![2])]
        );
    }

    #[test]
    fn what_the_tester_refuses_is_an_error() {
        for (spec, error) in [
            ("step a { SELECT 1;", "unterminated sql block at line 1"),
            (
                "step \"a\n\" {}",
                "unexpected newline in quoted identifier at line 1",
            ),
            ("step \"a", "unterminated quoted identifier at line 1"),
            (
                "\nstep a; { }",
                "syntax error at line 2: unexpected character \";\"",
            ),
        ] {
            assert_eq!(
                blocks(spec.as_bytes()).err().as_deref(),
                Some(error),
                "{spec:?}"
            );
        }
    }
}
