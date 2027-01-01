//! The SQL of a `.sqltest` file, as turso's sqltest runner reads it
//! (TODO.md item 4, decision D127): the test and setup blocks of
//! `postgres/conformance/pg-sqltests/**/*.sqltest` in turso's repository.
//!
//! `testing/sqltest/docs/dsl-spec.md` specifies the format, and the reader
//! follows turso's own, in `testing/sqltest/src/parser/`, at the commit
//! that `external.tsv` pins:
//!
//! - Outside a block, the lexer reads tokens (`Token` in `lexer.rs`): it
//!   skips spaces, tabs and carriage returns, and reads a newline, a
//!   comment from `#` to the end of the line, a string in double quotes
//!   with backslash escapes, a word (`@database`, `test`, a name, a SQLSTATE,
//!   a path, `:memory:` and the like) or a block. Nothing else is a token,
//!   and a file that holds anything else fails, as it fails the runner.
//! - A block runs from `{` to the matching `}`: the lexer counts the
//!   braces inside, looks at no quote, and reads `\{`, `\}` and `\\` as
//!   the character after the backslash, which counts as no brace
//!   (`extract_block_content`). A newline right after the `{` and one
//!   right before the `}` are not part of it.
//! - The parser expands the macros of each block (`expand_block_macros` in
//!   `mod.rs`): `{{repeat:N:text}}` is the text N times, and `{{N}}` is N,
//!   where N is a number, or `expr_depth_limit`, with `+M` or `-M`, for
//!   turso's own limit on an expression's depth. It trims the SQL of a
//!   block of white space at both ends.
//! - What comes before a block says what it holds: `test NAME`, `setup
//!   NAME`, `snapshot NAME` and `snapshot-eqp NAME` SQL; `matrix NAME` a
//!   template of SQL whose `$name`s the `@var` decorators before it fill,
//!   once for each combination of their values; `expect`, with a backend
//!   (`@tursopg`) and a modifier (`error`, `pattern`, `unordered`, `raw`)
//!   if it has them, an answer; and `@var NAME` a list of values. The
//!   directives (`@database`, `@setup`, `@skip-if`, `@sqlstate` and the
//!   rest) are words.
//!
//! Each test, setup and snapshot block is a [`Block`], which the corpus
//! splits as a script of its own. Two kinds are left out and counted: a
//! matrix's template, whose SQL holds its variables
//! ([`Blocks::matrices`]), and a block whose macros name
//! `expr_depth_limit` ([`Blocks::depth_limits`]), a constant of turso's
//! parser that this reader does not know. A block is taken whatever its
//! decorators and its file's directives say (`@skip`, `@skip-if postgres`,
//! `@backend`, `@requires`): they say where the runner runs it, and the
//! outcome of each statement comes from the oracle.

use super::Block;

/// What [`blocks`] finds in one file.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Blocks {
    /// The SQL of each test, setup and snapshot block, in order, each with
    /// the file's line on which each of its lines starts.
    pub blocks: Vec<Block>,
    /// The matrices, whose templates are left out.
    pub matrices: usize,
    /// The blocks left out because a macro of theirs names
    /// `expr_depth_limit`.
    pub depth_limits: usize,
}

/// The words that the lexer reads as tokens of their own, not as names
/// (`Token`).
const KEYWORDS: [&str; 37] = [
    "@database",
    "@setup",
    "@skip",
    "@skip-if",
    "@skip-file",
    "@skip-file-if",
    "mvcc",
    "sqlite",
    "@requires",
    "@requires-file",
    "trigger",
    "strict",
    "materialized_views",
    "custom_types",
    "index_method",
    "@backend",
    "@cross-check-integrity",
    "@sqlite-reference",
    "@var",
    "@verify-materialized-views",
    "@compat-gap",
    "@sqlstate",
    "setup",
    "test",
    "matrix",
    "snapshot",
    "snapshot-eqp",
    "expect",
    "error",
    "pattern",
    "unordered",
    "raw",
    "readonly",
    ":memory:",
    ":temp:",
    ":default:",
    ":default-no-rowidalias:",
];

/// The modifiers of an `expect` block.
const MODIFIERS: [&str; 4] = ["error", "pattern", "unordered", "raw"];

/// The most characters that one macro may write: far more than any of
/// turso's, and few enough that a mistyped count fails instead of
/// exhausting memory.
const MACRO_LIMIT: usize = 1 << 24;

/// A character of a block, with the file's line it comes from.
type Char = (char, u32);

/// What a block holds, from the words before it on its line.
#[derive(Debug, PartialEq, Eq)]
enum Kind {
    Sql,
    Matrix,
    Other,
}

/// `Identifier`: `[a-zA-Z_][a-zA-Z0-9_-]*`.
fn is_identifier(word: &str) -> bool {
    let mut chars = word.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// A name: an identifier that is no keyword.
fn is_name(word: &str) -> bool {
    is_identifier(word) && !KEYWORDS.contains(&word)
}

/// What a block holds, from the words before it since the last newline or
/// block; or `None` where the parser takes no block.
fn kind(words: &[&str]) -> Option<Kind> {
    if let [.., keyword, name] = words {
        if is_name(name) {
            match *keyword {
                "test" | "setup" | "snapshot" | "snapshot-eqp" => return Some(Kind::Sql),
                "matrix" => return Some(Kind::Matrix),
                "@var" => return Some(Kind::Other),
                _ => {}
            }
        }
    }
    // `expect [@backend] [modifier] {`.
    let mut rest = words;
    if let [before @ .., last] = rest {
        if MODIFIERS.contains(last) {
            rest = before;
        }
    }
    if let [before @ .., last] = rest {
        if last.starts_with('@') && !KEYWORDS.contains(last) {
            rest = before;
        }
    }
    matches!(rest, [.., "expect"]).then_some(Kind::Other)
}

/// The length of the word at the start of `s`, as the lexer reads the
/// longest token there (logos); or `None` for a character that starts no
/// token.
fn word_len(s: &str) -> Option<usize> {
    let run = |ok: fn(char) -> bool| s.find(|c: char| !ok(c)).unwrap_or(s.len());
    let first = s.chars().next()?;
    if first == '@' {
        // `AtIdentifier` and the directives: `@[a-zA-Z][a-zA-Z0-9_-]*`.
        let after = &s[1..];
        return after
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
            .then(|| {
                1 + after
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                    .unwrap_or(after.len())
            });
    }
    if first == ':' {
        return [":default-no-rowidalias:", ":memory:", ":temp:", ":default:"]
            .into_iter()
            .find(|db| s.starts_with(db))
            .map(str::len);
    }
    let identifier = if first.is_ascii_alphabetic() || first == '_' {
        run(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    } else {
        0
    };
    let digits = if first.is_ascii_digit() {
        run(|c| c.is_ascii_alphanumeric())
    } else {
        0
    };
    // `Path`: `[a-zA-Z0-9_./-]+\.[a-zA-Z0-9]+`, the longest prefix of the
    // run of its characters that ends in a dot and a letter or digit or
    // more, with something before the dot.
    let path_run = &s[..run(|c| c.is_ascii_alphanumeric() || "_./-".contains(c))];
    let mut path = 0;
    for end in (1..=path_run.len()).rev() {
        let head = &path_run[..end];
        let tail = head.trim_end_matches(|c: char| c.is_ascii_alphanumeric());
        if tail.len() < head.len() && tail.len() >= 2 && tail.ends_with('.') {
            path = end;
            break;
        }
    }
    let longest = identifier.max(digits).max(path);
    (longest > 0).then_some(longest)
}

/// The test, setup and snapshot blocks of a `.sqltest` file; or an error,
/// with its line, for a file that turso's runner would refuse, or one that
/// is not UTF-8, which it cannot read.
pub fn blocks(file: &[u8]) -> Result<Blocks, String> {
    let text = std::str::from_utf8(file).map_err(|e| format!("not UTF-8: {e}"))?;
    let mut out = Blocks::default();
    let mut line: u32 = 1;
    let mut words: Vec<&str> = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        match c {
            ' ' | '\t' | '\r' => rest = &rest[1..],
            '\n' => {
                line = line.saturating_add(1);
                words.clear();
                rest = &rest[1..];
            }
            '#' => rest = &rest[rest.find('\n').unwrap_or(rest.len())..],
            '"' => {
                let start = line;
                rest = string(&rest[1..], &mut line)
                    .ok_or_else(|| format!("line {start}: a string with no end"))?;
                words.push("\"");
            }
            '{' => {
                let start = line;
                let (content, after) = block(&rest[1..], &mut line)
                    .ok_or_else(|| format!("line {start}: a block with no end"))?;
                rest = after;
                match kind(&words) {
                    Some(Kind::Sql) => {
                        match expand(&content).map_err(|e| format!("line {start}: {e}"))? {
                            Some(sql) => out.blocks.push(sql_block(&sql, start)),
                            None => out.depth_limits += 1,
                        }
                    }
                    Some(Kind::Matrix) => out.matrices += 1,
                    Some(Kind::Other) => {}
                    None => {
                        return Err(format!("line {start}: a block after {:?}", words.join(" ")));
                    }
                }
                words.clear();
                words.push("{");
            }
            _ => {
                let n = word_len(rest).ok_or_else(|| {
                    format!("line {line}: {c:?}, which turso's lexer does not read")
                })?;
                words.push(&rest[..n]);
                rest = &rest[n..];
            }
        }
    }
    Ok(out)
}

/// What follows a string's opening quote, up to its closing quote
/// (`"([^"\\]|\\.)*"`): the text after it, or `None` for a string with no
/// end. A backslash escapes any character but a newline.
fn string<'a>(s: &'a str, line: &mut u32) -> Option<&'a str> {
    let mut chars = s.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return s.get(i + 1..),
            '\\' => match chars.next() {
                Some((_, '\n')) | None => return None,
                Some(_) => {}
            },
            '\n' => *line = line.saturating_add(1),
            _ => {}
        }
    }
    None
}

/// What follows a block's `{`, up to the matching `}`
/// (`extract_block_content`): its characters, with their lines, and the
/// text after it; or `None` for a block with no end.
fn block<'a>(s: &'a str, line: &mut u32) -> Option<(Vec<Char>, &'a str)> {
    let mut depth = 1usize;
    let mut content: Vec<Char> = Vec::new();
    let mut chars = s.char_indices().peekable();
    let mut first = true;
    while let Some((i, c)) = chars.next() {
        let at = *line;
        if c == '\n' {
            *line = line.saturating_add(1);
        }
        if std::mem::take(&mut first) && c == '\n' {
            continue;
        }
        match c {
            '\\' => match chars.peek() {
                Some(&(_, next @ ('{' | '}' | '\\'))) => {
                    chars.next();
                    content.push((next, at));
                }
                _ => content.push((c, at)),
            },
            '{' => {
                depth += 1;
                content.push((c, at));
            }
            '}' => {
                depth -= 1;
                if depth == 0 {
                    if content.last().is_some_and(|&(c, _)| c == '\n') {
                        content.pop();
                    }
                    return Some((content, s.get(i + 1..).unwrap_or_default()));
                }
                content.push((c, at));
            }
            _ => content.push((c, at)),
        }
    }
    None
}

/// Whether `chars` holds `pair` at `i`.
fn pair_at(chars: &[Char], i: usize, pair: [char; 2]) -> bool {
    matches!(chars.get(i..i + 2), Some([(a, _), (b, _)]) if [*a, *b] == pair)
}

/// A count of a macro (`eval_block_macro_count`): a number, or `None` for
/// one that names `expr_depth_limit`.
fn count(expr: &str) -> Result<Option<usize>, String> {
    let expr: String = expr.chars().filter(|c| !c.is_whitespace()).collect();
    let invalid = || format!("invalid repeat count expression: {expr}");
    if expr == "expr_depth_limit" {
        return Ok(None);
    }
    for sign in ["+", "-"] {
        if let Some(delta) = expr.strip_prefix(&format!("expr_depth_limit{sign}")) {
            delta.parse::<usize>().map_err(|_| invalid())?;
            return Ok(None);
        }
    }
    expr.parse::<usize>().map(Some).map_err(|_| invalid())
}

/// A block's characters with its macros expanded (`expand_block_macros`):
/// a character that a macro writes has the line of the macro's `{{`. `None`
/// when a macro names `expr_depth_limit`.
fn expand(content: &[Char]) -> Result<Option<Vec<Char>>, String> {
    let mut out: Vec<Char> = Vec::with_capacity(content.len());
    let mut i = 0;
    while i < content.len() {
        if !pair_at(content, i, ['{', '{']) {
            out.extend(content.get(i).copied());
            i += 1;
            continue;
        }
        let at = content.get(i).map_or(1, |&(_, line)| line);
        let start = i + 2;
        let end = (start..content.len())
            .find(|&j| pair_at(content, j, ['}', '}']))
            .ok_or("unterminated block macro")?;
        let body: String = content
            .get(start..end)
            .unwrap_or_default()
            .iter()
            .map(|&(c, _)| c)
            .collect();
        let body = body.trim();
        let written = if let Some(args) = body.strip_prefix("repeat:") {
            let (expr, text) = args
                .split_once(':')
                .ok_or("repeat macro is missing text to repeat")?;
            let Some(n) = count(expr)? else {
                return Ok(None);
            };
            n.checked_mul(text.chars().count())
                .filter(|&len| len <= MACRO_LIMIT)
                .ok_or_else(|| format!("a macro that writes more than {MACRO_LIMIT} characters"))?;
            text.repeat(n)
        } else {
            let Some(n) = count(body)? else {
                return Ok(None);
            };
            n.to_string()
        };
        out.extend(written.chars().map(|c| (c, at)));
        i = end + 2;
    }
    Ok(Some(out))
}

/// The block of SQL that `chars` trimmed of white space at both ends
/// holds, opened on line `start`.
fn sql_block(chars: &[Char], start: u32) -> Block {
    let first = chars.iter().position(|&(c, _)| !c.is_whitespace());
    let last = chars.iter().rposition(|&(c, _)| !c.is_whitespace());
    let sql = match (first, last) {
        (Some(a), Some(b)) => chars.get(a..=b).unwrap_or_default(),
        _ => &[],
    };
    let mut lines = vec![sql.first().map_or(start, |&(_, line)| line)];
    for (k, &(c, _)) in sql.iter().enumerate() {
        if c == '\n' {
            lines.extend(sql.get(k + 1).map(|&(_, line)| line));
        }
    }
    Block {
        text: sql.iter().map(|&(c, _)| c).collect::<String>().into_bytes(),
        lines,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each block's SQL, as text, with its lines.
    fn sql(file: &str) -> Vec<(String, Vec<u32>)> {
        blocks(file.as_bytes())
            .expect("blocks")
            .blocks
            .into_iter()
            .map(|b| (String::from_utf8(b.text).expect("utf-8"), b.lines))
            .collect()
    }

    fn error(file: &str) -> String {
        blocks(file.as_bytes()).expect_err("an error")
    }

    #[test]
    fn test_and_setup_blocks_hold_sql_and_expect_blocks_do_not() {
        let file = "\
@database :memory:

# A comment { with a brace
setup users {
    CREATE TABLE users (id int, name text);
    INSERT INTO users VALUES (1, 'a');
}

@setup users
@skip-if postgres \"a reason { with a brace\"
test select-users {
    SELECT id, name
    FROM users;
}
@sqlstate 42P01
expect error {
    relation \"missing\" does not exist
}
expect @tursopg unordered {
    1|a
}
";
        assert_eq!(
            sql(file),
            [
                (
                    "CREATE TABLE users (id int, name text);\n    \
                     INSERT INTO users VALUES (1, 'a');"
                        .to_owned(),
                    vec![5, 6]
                ),
                ("SELECT id, name\n    FROM users;".to_owned(), vec![12, 13]),
            ]
        );
    }

    #[test]
    fn braces_nest_quotes_do_not_count_and_backslashes_escape_three_characters() {
        // A brace inside quotes counts, and `\{`, `\}` and `\\` are the
        // character after the backslash and count as no brace.
        let file = "\
@database :memory:
test braces {
    SELECT '{\"a\": {\"b\": 1}}'::jsonb, '\\}', 'a\\\\\\\\b', E'\\n';
}
expect {
    x
}
setup one-line { SELECT 1; } test after { SELECT 2; }
expect { 2 }
";
        assert_eq!(
            sql(file),
            [
                (
                    "SELECT '{\"a\": {\"b\": 1}}'::jsonb, '}', 'a\\\\b', E'\\n';".to_owned(),
                    vec![3]
                ),
                ("SELECT 1;".to_owned(), vec![8]),
                ("SELECT 2;".to_owned(), vec![8]),
            ]
        );
    }

    #[test]
    fn macros_expand_and_a_depth_limit_leaves_the_block_out() {
        let file = "\
@database :memory:
test arrays {
    SELECT '{{repeat:1:{}}{1,2},{3,4}}'::int[],
        1{{repeat:3:, x}}, {{ 7 }}, {{repeat: 2 :ab }};
}
expect { x }
test depth {
    SELECT 1{{repeat:expr_depth_limit-1: OR 1}};
}
expect error { x }
";
        let found = blocks(file.as_bytes()).expect("blocks");
        assert_eq!(found.depth_limits, 1);
        assert_eq!(
            sql(file),
            [(
                "SELECT '{{1,2},{3,4}}'::int[],\n        1, x, x, x, 7, abab;".to_owned(),
                vec![3, 4]
            )]
        );
    }

    #[test]
    fn a_matrix_is_counted_and_left_out_and_a_snapshot_is_sql() {
        let file = "\
@database :memory:
@var mode { ROWS | GROUPS }
matrix frames {
    SELECT sum(k) OVER (ORDER BY k $mode UNBOUNDED PRECEDING) FROM t;
}
snapshot plan {
    SELECT 1;
}
snapshot-eqp plan2 {
    SELECT 2;
}
";
        let found = blocks(file.as_bytes()).expect("blocks");
        assert_eq!(found.matrices, 1);
        assert_eq!(found.depth_limits, 0);
        assert_eq!(
            sql(file),
            [
                ("SELECT 1;".to_owned(), vec![7]),
                ("SELECT 2;".to_owned(), vec![10]),
            ]
        );
    }

    #[test]
    fn an_empty_block_is_an_empty_block_on_its_line() {
        let file = "@database :memory:\ntest nothing {\n   \n}\nexpect {\n}\n";
        assert_eq!(sql(file), [(String::new(), vec![2])]);
    }

    #[test]
    fn a_file_the_runner_refuses_is_an_error_with_its_line() {
        assert!(error("test a {\n SELECT 1;\n").contains("line 1: a block with no end"));
        assert!(error("@skip \"open\ntest a { }").contains("line 1: a string with no end"));
        assert!(error("\n\ntest { SELECT 1; }").contains("line 3: a block after \"test\""));
        assert!(error("test test { SELECT 1; }").contains("a block after"));
        assert!(error("x\n{ SELECT 1; }").contains("line 2: a block after \"\""));
        assert!(error("test a { } | b").contains("line 1: '|', which"));
        assert!(error("test a { {{repeat:x:y}} }").contains("invalid repeat count"));
        assert!(error("test a { \\{\\{repeat:2:y }").contains("unterminated block macro"));
        assert!(error("test a {{{repeat:99999999999:y}}}").contains("more than"));
        assert!(blocks(b"test a { SELECT '\xff'; }").is_err());
    }

    #[test]
    fn words_are_read_as_turso_s_lexer_reads_them() {
        assert_eq!(word_len("@database :memory:"), Some(9));
        assert_eq!(word_len("@skip-if postgres"), Some(8));
        assert_eq!(word_len(":default-no-rowidalias: x"), Some(23));
        assert_eq!(word_len(":other:"), None);
        assert_eq!(word_len("select-users {"), Some(12));
        assert_eq!(word_len("42P01\n"), Some(5));
        assert_eq!(word_len("testing/database.db readonly"), Some(19));
        assert_eq!(word_len("2024.db"), Some(7));
        assert_eq!(word_len("a.b.c-d"), Some(5));
        assert_eq!(word_len("@1"), None);
        assert_eq!(word_len("|"), None);
    }
}
