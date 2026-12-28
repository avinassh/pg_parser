//! The `multibyte-text` input set: statements of the regression corpus
//! with their identifiers, the contents of their strings and their
//! comments written in characters of 2, 3 and 4 bytes in UTF-8 (TODO.md
//! item 30, decision D120).
//!
//! Positions, cursors and spans count bytes, and an error's cursor counts
//! characters, but few inputs of the other sets have a character of more
//! than one byte: 75 of PostgreSQL 18's 51,936 corpus statements, and
//! `server-check`'s 15 multibyte inputs. pglast once got the length of
//! statements with Unicode text wrong. Here every input has such text,
//! before and after the tokens that an error or a notice points at.
//!
//! ## Rewriting a statement
//!
//! A *source* is a statement of the corpus that `pg_lexer::scan` lexes
//! without an error, under the settings that psql sent it with, and that
//! has no NUL. Its text is rewritten token by token, from the scan's
//! spans, and every other byte stays:
//!
//! * an identifier that is not a keyword (`IDENT`), quoted or not, and a
//!   Unicode identifier (`U&"..."`) becomes a name of [`CHARS`], in the
//!   same quotes. Every occurrence of one identifier (its value, as the
//!   scanner downcases it) gets the same name. scan.l takes any byte from
//!   0x80 up in an identifier without quotes (`ident_start`, scan.l
//!   L332-L335), and downcases only ASCII letters in UTF-8
//!   (`downcase_identifier`, scansup.c L46-L80), so the capitals among
//!   [`CHARS`] stay as they are;
//! * one name in [`LONG`] is longer than 63 bytes, and its 64th byte is
//!   inside a character, so that PostgreSQL's truncation to
//!   `NAMEDATALEN - 1` bytes cuts the name before that character, short
//!   of 63 bytes, with a NOTICE that shows both (`truncate_identifier`,
//!   scansup.c L93-L105);
//! * a string's contents (`'...'`, `E'...'`, `$tag$...$tag$` and
//!   `U&'...'`) become 1 to 6 characters of [`CHARS`], in the same quotes
//!   or tags, but for the string after `UESCAPE`, the escape character,
//!   which has to be one byte;
//! * a comment's text becomes 1 to 6 characters of [`CHARS`], in a
//!   comment of the same kind;
//! * and one more comment of such text, `/* ... */` or `-- ...` and a
//!   newline, goes between two tokens, or before the first or after the
//!   last, with a space before it, so that it ends no operator. A `--`
//!   comment never follows a string, before which its newline could
//!   continue the string with the next (scan.l's `{quotecontinue}`, scan.l
//!   L226-L230), and no comment goes between the `N` of `N'...'` and its
//!   string, which scan.l reads as one word (`{xnstart}`).
//!
//! ```text
//! SELECT a FROM t WHERE b = 'x'
//!   ->  SELECT é字 FROM 🐘 /* Ωア */ WHERE 𝔸ñ = 'ß名😀'
//! ```
//!
//! Other tokens, keywords among them, keep their text, and so does
//! white space. A source's statement can change what it means, as when
//! an action compares a name with a word (`unrecognized row security
//! option`): nothing is expected of an input, the oracle judges it.
//!
//! ## The inputs
//!
//! A seeded generator (SplitMix64) makes [`COUNT`] inputs with seed
//! [`SEED`], each from a random source. An input's label names its
//! statement and what changed, as in `insert.sql:33 with 3 names (1 of
//! 64 bytes or more), 2 strings and 1 comment (#12)`. The inputs are a
//! function of the corpus (pinned by its manifest), the seed and the
//! count.

use std::collections::HashMap;

use pg_grammar_tables::TokenCode;
use pg_grammar_tables::active::tok;
use pg_lexer::scan;

use super::super::{Item, lex_config};
use crate::corpus::{self, Statement};
use crate::rng::Rng;

/// The seed of the inputs.
pub const SEED: u64 = 0;

/// How many inputs the set holds: about as long in `check` as the
/// `sentences-mutations` set takes (decision D120).
pub const COUNT: usize = 16_384;

/// One name in this many is longer than 63 bytes (module docs).
pub const LONG: usize = 8;

/// The characters of the text, by their length in UTF-8: 2, 3 and 4
/// bytes. Letters, some capitals among them, and symbols.
pub const CHARS: [[char; 6]; 3] = [
    ['é', 'ß', 'ñ', 'É', 'Ж', 'Ω'],
    ['名', '字', 'あ', 'ア', '한', '€'],
    ['😀', '🐘', '𝔸', '𠀀', '𓂀', '🀄'],
];

/// The bytes that PostgreSQL keeps of a name: `NAMEDATALEN - 1`.
const KEPT: usize = pg_lexer::NAMEDATALEN - 1;

/// The set's statements, from the corpus's `statements`, and a line that
/// says what they were made of.
pub fn items(statements: &[Statement], items: &mut Vec<Item>) -> Result<String, String> {
    let made = generate(statements, SEED, COUNT)?;
    let summary = made.summary();
    items.extend(made.inputs.into_iter().map(|input| Item {
        set: "multibyte-text",
        label: input.label,
        sql: input.sql,
        gucs: input.gucs,
    }));
    Ok(summary)
}

/// One input of the set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rewritten {
    pub sql: String,
    pub label: String,
    pub gucs: pg_oracle::Gucs,
    /// How many identifiers were rewritten, and how many of the names
    /// given to them are longer than 63 bytes.
    pub names: usize,
    pub long: usize,
    /// How many strings and comments were rewritten, the comment added
    /// among them.
    pub strings: usize,
    pub comments: usize,
}

/// The inputs, with what was made of the corpus.
#[derive(Debug, Default)]
pub struct Generated {
    pub inputs: Vec<Rewritten>,
    pub seed: u64,
    /// The corpus's statements, and how many are sources.
    pub statements: usize,
    pub sources: usize,
}

impl Generated {
    /// One line: the inputs and what was rewritten in them.
    pub fn summary(&self) -> String {
        let sum = |f: fn(&Rewritten) -> usize| -> usize { self.inputs.iter().map(f).sum() };
        format!(
            "multibyte-text: {} inputs with {} names ({} of 64 bytes or more), {} strings \
             and {} comments in characters of 2 to 4 bytes; seed {}, from {} sources of {} \
             corpus statements",
            self.inputs.len(),
            sum(|r| r.names),
            sum(|r| r.long),
            sum(|r| r.strings),
            sum(|r| r.comments),
            self.seed,
            self.sources,
            self.statements,
        )
    }
}

/// What a source's text is made of, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    /// Text that stays as it is: a token, or white space between tokens.
    Keep(std::ops::Range<usize>),
    /// White space and comments between tokens, whose comments are
    /// rewritten.
    Gap(std::ops::Range<usize>),
    /// An identifier: its value, and what goes before and after the name
    /// (`"` and `"`, or nothing).
    Name {
        key: String,
        open: String,
        close: String,
    },
    /// A string: what goes before and after its contents.
    Str { open: String, close: String },
}

/// A statement that an input can be made from.
struct Source<'a> {
    st: &'a Statement,
    pieces: Vec<Piece>,
    /// For each place between tokens where a comment can go, the index
    /// of the [`Piece`] before which it goes, and whether a `--` comment
    /// can.
    slots: Vec<(usize, bool)>,
}

/// `count` inputs, made with `seed` from the sources among `statements`.
pub fn generate(statements: &[Statement], seed: u64, count: usize) -> Result<Generated, String> {
    let sources: Vec<Source<'_>> = statements.iter().filter_map(source).collect();
    if sources.is_empty() {
        return Err("multibyte-text: no statement of the corpus lexes".into());
    }
    let mut made = Generated {
        seed,
        statements: statements.len(),
        sources: sources.len(),
        ..Generated::default()
    };
    let mut rng = Rng::new(seed);
    for i in 0..count {
        let source = sources
            .get(rng.below(sources.len()))
            .ok_or("multibyte-text: a source out of range")?;
        made.inputs.push(rewrite(source, &mut rng, i)?);
    }
    Ok(made)
}

/// `st` as a source, or `None` (module docs).
fn source(st: &Statement) -> Option<Source<'_>> {
    let text = st.text.as_str();
    if text.contains('\0') {
        return None;
    }
    let scanned = scan(text, lex_config(corpus::gucs(&st.settings))).ok()?;
    let tokens = scanned.tokens();
    if tokens.is_empty() {
        return None;
    }
    let mut pieces = Vec::with_capacity(2 * tokens.len() + 1);
    let mut slots = Vec::with_capacity(tokens.len() + 1);
    let mut at = 0;
    let mut after_string = false;
    let mut prev: Option<TokenCode> = None;
    for token in tokens {
        let (start, end) = (token.start as usize, token.end as usize);
        if start < at || end < start {
            return None;
        }
        // `N'...'` is two tokens of one word (scan.l's `{xnstart}`), and
        // a comment between them would make the N a name.
        if !(prev == Some(tok::NCHAR) && start == at) {
            slots.push((pieces.len(), !after_string));
        }
        pieces.push(Piece::Gap(at..start));
        let spelled = text.get(start..end)?;
        let piece = match token.code {
            tok::IDENT | tok::UIDENT => {
                let key = scanned.str_value(token)?.to_owned();
                let (open, close) = if spelled.starts_with('"') {
                    ("\"", "\"")
                } else if token.code == tok::UIDENT {
                    (spelled.get(..3)?, "\"")
                } else {
                    ("", "")
                };
                Piece::Name {
                    key,
                    open: open.to_owned(),
                    close: close.to_owned(),
                }
            }
            // The escape character after UESCAPE stays.
            tok::SCONST if prev == Some(tok::UESCAPE) => Piece::Keep(start..end),
            tok::SCONST | tok::USCONST => match quotes(spelled) {
                Some((open, close)) => Piece::Str {
                    open: open.to_owned(),
                    close: close.to_owned(),
                },
                None => Piece::Keep(start..end),
            },
            _ => Piece::Keep(start..end),
        };
        pieces.push(piece);
        after_string = matches!(
            token.code,
            tok::SCONST | tok::USCONST | tok::BCONST | tok::XCONST
        );
        prev = Some(token.code);
        at = end;
    }
    slots.push((pieces.len(), !after_string));
    pieces.push(Piece::Gap(at..text.len()));
    Some(Source { st, pieces, slots })
}

/// What goes before and after a string's contents, from its text: `'`,
/// `E'`, `U&'` or a dollar quote's tag, and `'` or the tag.
fn quotes(spelled: &str) -> Option<(&str, &str)> {
    let bytes = spelled.as_bytes();
    match *bytes {
        [b'\'', ..] => Some(("'", "'")),
        [b'E' | b'e', b'\'', ..] => Some((spelled.get(..2)?, "'")),
        [b'U' | b'u', b'&', b'\'', ..] => Some((spelled.get(..3)?, "'")),
        [b'$', ..] => {
            let tag = spelled.get(..spelled.get(1..)?.find('$')? + 2)?;
            (spelled.len() >= 2 * tag.len() && spelled.ends_with(tag)).then_some((tag, tag))
        }
        _ => None,
    }
}

/// `source` rewritten (module docs).
fn rewrite(source: &Source<'_>, rng: &mut Rng, i: usize) -> Result<Rewritten, String> {
    let text = source.st.text.as_str();
    let mut names: HashMap<&str, String> = HashMap::new();
    let (mut renamed, mut long, mut strings, mut comments) = (0, 0, 0, 0);
    // The comment to add, and where.
    let &(slot, line_ok) = source
        .slots
        .get(rng.below(source.slots.len()))
        .ok_or("multibyte-text: a slot out of range")?;
    let added = if line_ok && rng.below(2) == 0 {
        format!(" -- {}\n", chars(rng))
    } else {
        format!(" /* {} */ ", chars(rng))
    };
    let mut sql = String::with_capacity(2 * text.len() + 64);
    for (n, piece) in source.pieces.iter().enumerate() {
        if n == slot {
            sql.push_str(&added);
            comments += 1;
        }
        match piece {
            Piece::Keep(range) => sql.push_str(text.get(range.clone()).unwrap_or_default()),
            Piece::Gap(range) => {
                let gap = text.get(range.clone()).unwrap_or_default();
                match rewrite_comments(gap, rng) {
                    Some((rewritten, n)) => {
                        sql.push_str(&rewritten);
                        comments += n;
                    }
                    None => sql.push_str(gap),
                }
            }
            Piece::Name { key, open, close } => {
                let name = names.entry(key.as_str()).or_insert_with(|| {
                    if rng.below(LONG) == 0 {
                        long_name(rng)
                    } else {
                        short_name(rng)
                    }
                });
                renamed += 1;
                long += usize::from(name.len() > KEPT);
                sql.push_str(open);
                sql.push_str(name);
                sql.push_str(close);
            }
            Piece::Str { open, close } => {
                sql.push_str(open);
                sql.push_str(&chars(rng));
                sql.push_str(close);
                strings += 1;
            }
        }
    }
    let file = source.st.file.rsplit('/').next().unwrap_or(&source.st.file);
    let plural = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
    let label = format!(
        "{file}:{} with {} ({long} of 64 bytes or more), {} and {} (#{i})",
        source.st.line,
        plural(renamed, "name"),
        plural(strings, "string"),
        plural(comments, "comment"),
    );
    Ok(Rewritten {
        sql,
        label,
        gucs: corpus::gucs(&source.st.settings),
        names: renamed,
        long,
        strings,
        comments,
    })
}

/// The text between two tokens with each comment's text rewritten, and
/// how many comments it holds, or `None` if it holds anything but white
/// space and comments.
fn rewrite_comments(gap: &str, rng: &mut Rng) -> Option<(String, usize)> {
    if !gap.contains("--") && !gap.contains("/*") {
        return gap
            .bytes()
            .all(|b| b.is_ascii_whitespace() || b == 0x0b)
            .then(|| (gap.to_owned(), 0));
    }
    let mut out = String::with_capacity(gap.len() + 16);
    let mut n = 0;
    let mut rest = gap;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("--") {
            // To the newline, which stays.
            let end = after.find(['\n', '\r']).unwrap_or(after.len());
            out.push_str("-- ");
            out.push_str(&chars(rng));
            rest = after.get(end..)?;
            n += 1;
        } else if rest.starts_with("/*") {
            // Comments nest (scan.l's xc state).
            let bytes = rest.as_bytes();
            let (mut depth, mut k) = (0usize, 0usize);
            loop {
                match bytes.get(k..k + 2)? {
                    b"/*" => {
                        depth += 1;
                        k += 2;
                    }
                    b"*/" => {
                        depth -= 1;
                        k += 2;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => k += 1,
                }
            }
            out.push_str("/* ");
            out.push_str(&chars(rng));
            out.push_str(" */");
            rest = rest.get(k..)?;
            n += 1;
        } else if c.is_ascii_whitespace() || c == '\u{b}' {
            out.push(c);
            rest = rest.get(1..)?;
        } else {
            return None;
        }
    }
    Some((out, n))
}

/// A random character of [`CHARS`]: first its length, then the character.
fn char_of(rng: &mut Rng, bytes: usize) -> char {
    let row = CHARS.get(bytes.saturating_sub(2)).unwrap_or(&CHARS[0]);
    row.get(rng.below(row.len())).copied().unwrap_or('é')
}

/// 1 to 6 random characters of [`CHARS`].
fn chars(rng: &mut Rng) -> String {
    (0..1 + rng.below(6))
        .map(|_| {
            let bytes = 2 + rng.below(3);
            char_of(rng, bytes)
        })
        .collect()
}

/// A name of 1 to 4 characters.
fn short_name(rng: &mut Rng) -> String {
    (0..1 + rng.below(4))
        .map(|_| {
            let bytes = 2 + rng.below(3);
            char_of(rng, bytes)
        })
        .collect()
}

/// A name longer than [`KEPT`] bytes whose byte `KEPT` is inside a
/// character, so that truncation cuts it before that character. While a
/// character could end exactly at `KEPT` bytes, it is drawn from the
/// lengths that do not; then 0 to 7 more follow.
fn long_name(rng: &mut Rng) -> String {
    let mut name = String::new();
    while name.len() <= KEPT {
        let room = KEPT - name.len();
        let lengths: &[usize] = match room {
            4 => &[2, 3],
            3 => &[4],
            2 => &[3, 4],
            _ => &[2, 3, 4],
        };
        let bytes = lengths.get(rng.below(lengths.len())).copied().unwrap_or(2);
        name.push(char_of(rng, bytes));
    }
    for _ in 0..rng.below(8) {
        let bytes = 2 + rng.below(3);
        name.push(char_of(rng, bytes));
    }
    name
}

#[cfg(test)]
mod tests {
    use pg_lexer::LexConfig;
    use pg_psql_split::{Protocol, Settings};

    use super::*;

    fn statement(line: u32, text: &str) -> Statement {
        Statement {
            file: "src/test/regress/sql/t.sql".into(),
            blob: String::new(),
            n: 0,
            line,
            protocol: Protocol::Simple,
            sent_by: None,
            settings: Settings::default(),
            notes: Vec::new(),
            text: text.into(),
        }
    }

    /// Sources with every kind of token that is rewritten, and some that
    /// are not.
    const SOURCES: [&str; 8] = [
        "SELECT a, \"B c\", t.a FROM t WHERE b = 'x' -- the end",
        "SELECT E'a\\'b', $$x$$, $f$y$f$, B'01', X'1f', N'n' /* a /* nested */ comment */",
        "SELECT U&'d!0061t' UESCAPE '!', U&\"d\\0061t\"",
        "SELECT 'a'\n'b' AS \"Q\"",
        "/* first */ CREATE TABLE t (a int) -- last",
        "SELECT 1 + -2 * 3 <> 4",
        "select a<-1 from t",
        "SELECT 'first' -- a comment\n'second'",
    ];

    fn statements() -> Vec<Statement> {
        let mut list: Vec<Statement> = SOURCES
            .iter()
            .enumerate()
            .map(|(i, text)| statement(u32::try_from(i).expect("few") + 1, text))
            .collect();
        // None of these is a source.
        list.push(statement(100, "SELECT 'unterminated"));
        list.push(statement(101, "SELECT a\0"));
        list.push(statement(102, "-- only a comment"));
        list
    }

    /// The tokens of `sql`: codes, and for the tokens that are not
    /// rewritten, their text.
    fn shape(sql: &str) -> Vec<(TokenCode, Option<String>)> {
        let out = scan(sql, LexConfig::default()).expect("lexes");
        let mut after_uescape = false;
        out.tokens()
            .iter()
            .map(|t| {
                let text = match t.code {
                    tok::IDENT | tok::UIDENT | tok::USCONST => None,
                    tok::SCONST if !after_uescape => None,
                    _ => Some(out.text(t).to_owned()),
                };
                after_uescape = t.code == tok::UESCAPE;
                (t.code, text)
            })
            .collect()
    }

    /// How many notices the filter raises on `sql`.
    fn filter_notices(sql: &str) -> usize {
        let mut filter = pg_lexer::Filter::new(pg_lexer::Lexer::new(sql, LexConfig::default()));
        let (mut buf, mut notices) = (Vec::new(), Vec::new());
        loop {
            let mut sink = pg_lexer::Sink {
                buf: &mut buf,
                notices: &mut notices,
            };
            if filter.next_token(&mut sink).expect("lexes").code == 0 {
                return notices.len();
            }
        }
    }

    #[test]
    fn a_string_keeps_its_quotes() {
        assert_eq!(quotes("'x'"), Some(("'", "'")));
        assert_eq!(quotes("e'x'"), Some(("e'", "'")));
        assert_eq!(quotes("U&'x'"), Some(("U&'", "'")));
        assert_eq!(quotes("$$x$$"), Some(("$$", "$$")));
        assert_eq!(quotes("$f$x$f$"), Some(("$f$", "$f$")));
        assert_eq!(quotes("$f$"), None);
        assert_eq!(quotes("B'01'"), None);
    }

    /// Each input lexes to its source's tokens, but for the names and
    /// strings, which have characters of 2 to 4 bytes and nothing else
    /// inside their quotes, and the comment added; a name of 64 bytes or
    /// more is cut inside a character, with the NOTICE.
    #[test]
    fn each_input_has_its_sources_tokens_with_multibyte_names_and_strings() {
        let list = statements();
        let made = generate(&list, 5, 400).expect("inputs");
        assert_eq!((made.statements, made.sources), (list.len(), SOURCES.len()));
        let all: Vec<char> = CHARS.iter().flatten().copied().collect();
        for (n, row) in CHARS.iter().enumerate() {
            assert!(row.iter().all(|c| c.len_utf8() == n + 2), "{row:?}");
        }
        let multibyte = |s: &str| !s.is_empty() && s.chars().all(|c| all.contains(&c));
        let mut cut = 0;
        for r in &made.inputs {
            let line: u32 = r.label["t.sql:".len()..]
                .split(' ')
                .next()
                .and_then(|n| n.parse().ok())
                .expect("a line");
            let source = SOURCES[line as usize - 1];
            // The two strings of the last source become one when a `--`
            // comment goes between them: never.
            assert_eq!(shape(&r.sql), shape(source), "{:?} from {source:?}", r.sql);
            let out = scan(&r.sql, LexConfig::default()).expect("lexes");
            for t in out.tokens() {
                let text = out.text(t);
                match t.code {
                    tok::IDENT => {
                        let name = text.trim_matches('"');
                        assert!(multibyte(name), "{text:?} in {:?}", r.sql);
                        let value = out.str_value(t).expect("a value");
                        if name.len() > KEPT {
                            // Cut before the character that holds byte 63.
                            assert!(!name.is_char_boundary(KEPT), "{name:?}");
                            assert!(value.len() < KEPT && name.starts_with(value));
                            assert!(
                                name[value.len()..]
                                    .chars()
                                    .next()
                                    .is_some_and(|c| { value.len() + c.len_utf8() > KEPT })
                            );
                            cut += 1;
                        } else {
                            assert_eq!(value, name);
                        }
                    }
                    tok::SCONST if text.starts_with('$') || text.starts_with('\'') => {
                        let inner = out.str_value(t).expect("a value");
                        assert!(multibyte(inner) || inner == "!", "{text:?}");
                    }
                    _ => {}
                }
            }
            // A NOTICE for each name of 64 bytes or more, and nothing else:
            // the filter cuts a U&"..." name.
            assert_eq!(filter_notices(&r.sql), r.long, "{:?}", r.sql);
            assert!(r.comments >= 1, "{:?}", r.sql);
        }
        assert!(cut > 0, "no name was cut");
        // Every kind of string and comment, rewritten.
        let any = |what: &dyn Fn(&str) -> bool| made.inputs.iter().any(|r| what(&r.sql));
        assert!(any(&|s| s.starts_with("SELECT E'") && !s.contains("\\'")));
        assert!(any(&|s| s.contains("$f$") && !s.contains("$f$y$f$")));
        assert!(any(&|s| s.contains("UESCAPE '!'") && !s.contains("d!0061t")));
        assert!(any(&|s| s.starts_with("/* ") && !s.contains("first")));
        assert!(any(&|s| s.contains(" -- ") && !s.contains("the end")));
        assert!(any(&|s| s.contains("B'01', X'1f'")));
        // The same identifier gets the same name: t in t.a and FROM t.
        let first = made
            .inputs
            .iter()
            .find(|r| r.label.starts_with("t.sql:1 "))
            .expect("an input of the first source");
        let out = scan(&first.sql, LexConfig::default()).expect("lexes");
        let idents: Vec<&str> = out
            .tokens()
            .iter()
            .filter(|t| t.code == tok::IDENT)
            .map(|t| out.text(t))
            .collect();
        assert_eq!(idents.len(), 6, "{idents:?}");
        assert_eq!(idents[0], idents[3], "a in a and t.a: {idents:?}");
        assert_eq!(idents[2], idents[4], "t in t.a and FROM t: {idents:?}");
        assert!(idents[1].starts_with('"'), "{idents:?}");
    }

    #[test]
    fn a_long_name_is_cut_inside_a_character() {
        let mut rng = Rng::new(1);
        for _ in 0..2_000 {
            let name = long_name(&mut rng);
            assert!(
                name.len() > KEPT && !name.is_char_boundary(KEPT),
                "{name:?}"
            );
            assert!(name.chars().all(|c| c.len_utf8() >= 2), "{name:?}");
            let sql = format!("SELECT 1 AS \"{name}\", 2 AS {name}");
            let out = scan(&sql, LexConfig::default()).expect("lexes");
            let notices: Vec<&str> = out.notices().iter().map(|n| n.message.as_str()).collect();
            assert_eq!(notices.len(), 2, "{sql:?}");
            assert!(notices[0].contains("will be truncated to"), "{notices:?}");
        }
    }

    #[test]
    fn comments_between_tokens_are_rewritten_and_nothing_else() {
        let mut rng = Rng::new(0);
        let (out, n) = rewrite_comments(" -- a\n /* b /* c */ d */\t", &mut rng).expect("a gap");
        assert_eq!(n, 2);
        assert!(out.starts_with(" -- ") && out.ends_with(" */\t"), "{out:?}");
        assert!(!out.contains('a') && !out.contains('b'), "{out:?}");
        assert_eq!(
            rewrite_comments(" \n", &mut rng),
            Some((" \n".to_owned(), 0))
        );
        assert_eq!(rewrite_comments(" x ", &mut rng), None);
        assert_eq!(rewrite_comments("/* open", &mut rng), None);
    }

    #[test]
    fn a_seed_makes_the_same_inputs() {
        let list = statements();
        let a = generate(&list, 3, 50).expect("inputs");
        let b = generate(&list, 3, 50).expect("inputs");
        assert_eq!(a.inputs, b.inputs);
        let c = generate(&list, 4, 50).expect("inputs");
        assert_ne!(a.inputs, c.inputs);
        let summary = a.summary();
        assert!(
            summary.starts_with("multibyte-text: 50 inputs with "),
            "{summary}"
        );
        assert!(
            summary.ends_with("seed 3, from 8 sources of 11 corpus statements"),
            "{summary}"
        );
        assert!(generate(&list[SOURCES.len()..], 0, 1).is_err());
    }
}
