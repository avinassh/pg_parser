//! The `prefixes` and `edits` input sets: statements of the regression
//! corpus cut short at each token boundary, and with one token deleted,
//! repeated or swapped with the next (TODO.md item 23, second bullet;
//! decision D124). Each input is one statement, under the settings that
//! psql sent it with. Nothing is expected of an input: the oracle judges
//! it, and most fail. Where the error is found cannot differ from
//! PostgreSQL, since the tables are Bison's, but what runs before it can:
//! many states have a default reduction, so the parser can reduce between
//! the bad token and the error, and gram.y's actions run and can raise
//! errors and notices of their own, and the filter reads ahead of the bad
//! token and can rewrite it.
//!
//! ## Sources
//!
//! A *source* is a statement of the corpus with no NUL that
//! `pg_lexer::scan` lexes without an error under its settings. Its
//! *tokens* are the scan's, without a last `;`, which psql sends with the
//! statement: a cut just before it gives the statement that the corpus
//! already has, but for its length, and an edit of it gives little else.
//!
//! ## `prefixes`
//!
//! For a source of `m` tokens, its text up to the end of token `k`, for
//! `k` from 1 to `m - 1`: at `m` it would be the statement, but for a
//! last `;`. The cut text need not lex as the source's first `k` tokens:
//! cut just after the `N` of `N'...'`, the `N` is a name. A text that an
//! earlier input has under the same settings is left out, since the
//! corpus's statements share their first tokens (`SELECT`, `CREATE TABLE
//! t`) thousands of times. There is no draw: the set is a function of the
//! corpus. A label names the statement and the cut, as in
//! `create_table.sql:120 cut after token 3 of 9 (#12)`.
//!
//! ## `edits`
//!
//! One input per source, made with seed [`SEED`] by SplitMix64: one of
//! three edits, at a random token `i`:
//!
//! ```text
//! delete  i         text[..start(i)] " " text[end(i)..]
//! repeat  i         text[..end(i)] " " token(i) text[end(i)..]
//! swap    i, i + 1  text[..start(i)] " " token(i + 1) gap token(i) " "
//!                   text[end(i + 1)..], where gap is the text between the
//!                   two tokens, or " " if there is none
//! ```
//!
//! The spaces keep the tokens around the edit apart. A source of one
//! token can only be repeated. The edited text is kept only if it scans
//! as the source's tokens with the edit made, compared by token code.
//! That fails, for one, when an edit parts the `N` of `N'...'` from its
//! string: scan.l reads the `N` as the keyword `NCHAR` only when a quote
//! follows it (`{xnstart}`, scan.l L519-L543), and as a name otherwise.
//! Then another edit is drawn, [`TRIES`] in all, and a source with no
//! edit that holds gives no input. An edited text that an earlier input
//! has is left out, as above. A label names the statement and the edit,
//! as in `insert.sql:33 with token 5 of 12 ("VALUES") swapped with the
//! next (#7)`.

use std::collections::HashSet;

use pg_grammar_tables::TokenCode;
use pg_lexer::{Token, scan};
use pg_oracle::Gucs;

use super::super::{Item, lex_config};
use crate::corpus::{self, Statement};
use crate::rng::Rng;

/// The seed of the `edits` set.
pub const SEED: u64 = 0;

/// How many edits to draw for a source before it gives no input.
pub const TRIES: usize = 8;

/// The edits, in the order the generator numbers them.
pub const EDITS: [&str; 3] = ["deleted", "repeated", "swapped with the next"];

/// The `prefixes` set's statements, from the corpus's `statements`, and
/// a line that says what they were made of.
pub fn prefix_items(statements: &[Statement], items: &mut Vec<Item>) -> Result<String, String> {
    let made = prefixes(statements)?;
    let summary = made.summary();
    items.extend(made.inputs);
    Ok(summary)
}

/// The `edits` set's statements, from the corpus's `statements`, and a
/// line that says what they were made of.
pub fn edit_items(statements: &[Statement], items: &mut Vec<Item>) -> Result<String, String> {
    let made = edits(statements, SEED)?;
    let summary = made.summary();
    items.extend(made.inputs);
    Ok(summary)
}

/// The `prefixes` set, with what was made of the corpus.
#[derive(Default)]
pub struct Prefixes {
    pub inputs: Vec<Item>,
    /// The corpus's statements, how many are sources, and how many
    /// prefixes were left out as the same as an earlier one.
    pub statements: usize,
    pub sources: usize,
    pub repeats: usize,
}

impl Prefixes {
    /// One line: the inputs and what they came from.
    pub fn summary(&self) -> String {
        format!(
            "prefixes: {} inputs, each corpus statement cut at each token boundary; from {} \
             sources of {} corpus statements, {} prefixes left out as the same as an earlier one",
            self.inputs.len(),
            self.sources,
            self.statements,
            self.repeats,
        )
    }
}

/// The `edits` set, with what was made of the corpus.
#[derive(Default)]
pub struct Edits {
    pub inputs: Vec<Item>,
    pub seed: u64,
    /// The corpus's statements and how many are sources.
    pub statements: usize,
    pub sources: usize,
    /// How many inputs each of [`EDITS`] made.
    pub by_edit: [usize; EDITS.len()],
    /// The sources that gave no input: no edit held in [`TRIES`] draws,
    /// or each that held gave a text that an earlier input has.
    pub none: usize,
    pub repeats: usize,
}

impl Edits {
    /// One line: the inputs by edit, and what they came from.
    pub fn summary(&self) -> String {
        let [deleted, repeated, swapped] = self.by_edit;
        format!(
            "edits: {} inputs, a token deleted in {deleted}, repeated in {repeated} and swapped \
             with the next in {swapped}; seed {}, from {} sources of {} corpus statements, {} \
             with no edit that scans as made and {} with only edits the same as an earlier one",
            self.inputs.len(),
            self.seed,
            self.sources,
            self.statements,
            self.none,
            self.repeats,
        )
    }
}

/// A statement that inputs can be made from.
struct Source<'a> {
    st: &'a Statement,
    gucs: Gucs,
    /// Its tokens, without a last `;`.
    tokens: Vec<Token>,
}

impl Source<'_> {
    /// `file:line`, with the file's name only.
    fn place(&self) -> String {
        let file = self.st.file.rsplit('/').next().unwrap_or(&self.st.file);
        format!("{file}:{}", self.st.line)
    }
}

/// `st` as a source, or `None` (module docs).
fn source(st: &Statement) -> Option<Source<'_>> {
    if st.text.contains('\0') {
        return None;
    }
    let gucs = corpus::gucs(&st.settings);
    let scanned = scan(&st.text, lex_config(gucs)).ok()?;
    let mut tokens = scanned.tokens().to_vec();
    if tokens
        .last()
        .is_some_and(|t| t.code == TokenCode::from(b';'))
    {
        tokens.pop();
    }
    (!tokens.is_empty()).then_some(Source { st, gucs, tokens })
}

/// What tells two inputs apart: the text and the settings it is scanned
/// under.
type Key = (bool, u8, bool, String);

fn key(gucs: Gucs, sql: &str) -> Key {
    (
        gucs.standard_conforming_strings,
        gucs.backslash_quote as u8,
        gucs.escape_string_warning,
        sql.to_owned(),
    )
}

/// The `prefixes` set (module docs).
pub fn prefixes(statements: &[Statement]) -> Result<Prefixes, String> {
    let mut made = Prefixes {
        statements: statements.len(),
        ..Prefixes::default()
    };
    let mut seen: HashSet<Key> = HashSet::new();
    for source in statements.iter().filter_map(source) {
        made.sources += 1;
        let m = source.tokens.len();
        for (k, token) in source.tokens.iter().enumerate().take(m - 1) {
            let sql = source
                .st
                .text
                .get(..token.end as usize)
                .ok_or("prefixes: a token off the text")?;
            if !seen.insert(key(source.gucs, sql)) {
                made.repeats += 1;
                continue;
            }
            let i = made.inputs.len();
            made.inputs.push(Item {
                set: "prefixes",
                label: format!("{} cut after token {} of {m} (#{i})", source.place(), k + 1),
                sql: sql.to_owned(),
                gucs: source.gucs,
            });
        }
    }
    if made.inputs.is_empty() {
        return Err("prefixes: no statement of the corpus has two tokens".into());
    }
    Ok(made)
}

/// The `edits` set, made with `seed` (module docs).
pub fn edits(statements: &[Statement], seed: u64) -> Result<Edits, String> {
    let mut made = Edits {
        seed,
        statements: statements.len(),
        ..Edits::default()
    };
    let mut seen: HashSet<Key> = HashSet::new();
    let mut rng = Rng::new(seed);
    for source in statements.iter().filter_map(source) {
        made.sources += 1;
        let m = source.tokens.len();
        let mut held = false;
        let mut kept = None;
        for _ in 0..TRIES {
            let edit = if m == 1 { 1 } else { rng.below(EDITS.len()) };
            // A swap takes token i and the one after it.
            let at = rng.below(if edit == 2 { m - 1 } else { m });
            let Some(sql) = edited(&source, edit, at)? else {
                continue;
            };
            held = true;
            if seen.insert(key(source.gucs, &sql)) {
                kept = Some((edit, at, sql));
                break;
            }
        }
        let Some((edit, at, sql)) = kept else {
            if held {
                made.repeats += 1;
            } else {
                made.none += 1;
            }
            continue;
        };
        if let Some(n) = made.by_edit.get_mut(edit) {
            *n += 1;
        }
        let token = source.tokens.get(at).ok_or("edits: a token out of range")?;
        let text = source
            .st
            .text
            .get(token.start as usize..token.end as usize)
            .ok_or("edits: a token off the text")?;
        let i = made.inputs.len();
        made.inputs.push(Item {
            set: "edits",
            label: format!(
                "{} with token {} of {m} ({}) {} (#{i})",
                source.place(),
                at + 1,
                shown(text),
                EDITS.get(edit).copied().unwrap_or("edited"),
            ),
            sql,
            gucs: source.gucs,
        });
    }
    if made.inputs.is_empty() {
        return Err("edits: no statement of the corpus could be edited".into());
    }
    Ok(made)
}

/// `source`'s text with edit `edit` (an index of [`EDITS`]) made at token
/// `at`, if it scans as the source's tokens with the edit made.
fn edited(source: &Source<'_>, edit: usize, at: usize) -> Result<Option<String>, String> {
    let text = source.st.text.as_str();
    let span = |i: usize| -> Result<(usize, usize), String> {
        let t = source.tokens.get(i).ok_or("edits: a token out of range")?;
        Ok((t.start as usize, t.end as usize))
    };
    let part = |from: usize, to: usize| text.get(from..to).ok_or("edits: a token off the text");
    let mut codes: Vec<TokenCode> = source.tokens.iter().map(|t| t.code).collect();
    let (start, end) = span(at)?;
    let sql = match edit {
        0 => {
            codes.remove(at);
            [part(0, start)?, " ", part(end, text.len())?].concat()
        }
        1 => {
            codes.insert(
                at,
                codes
                    .get(at)
                    .copied()
                    .ok_or("edits: a token out of range")?,
            );
            [
                part(0, end)?,
                " ",
                part(start, end)?,
                part(end, text.len())?,
            ]
            .concat()
        }
        _ => {
            let (next_start, next_end) = span(at + 1)?;
            codes.swap(at, at + 1);
            let gap = part(end, next_start)?;
            [
                part(0, start)?,
                " ",
                part(next_start, next_end)?,
                if gap.is_empty() { " " } else { gap },
                part(start, end)?,
                " ",
                part(next_end, text.len())?,
            ]
            .concat()
        }
    };
    // The source's last `;`, which the edit leaves in place, is a token of
    // the edited text too.
    let Ok(scanned) = scan(&sql, lex_config(source.gucs)) else {
        return Ok(None);
    };
    let mut got: Vec<TokenCode> = scanned.tokens().iter().map(|t| t.code).collect();
    if got.len() == codes.len() + 1 && got.last() == Some(&TokenCode::from(b';')) {
        got.pop();
    }
    Ok((got == codes).then_some(sql))
}

/// A token's text for a label: quoted, and cut after 24 characters.
fn shown(text: &str) -> String {
    let mut cut: String = text.chars().take(24).collect();
    if cut.len() < text.len() {
        cut.push_str("...");
    }
    format!("{cut:?}")
}

#[cfg(test)]
mod tests {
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

    fn statements(texts: &[&str]) -> Vec<Statement> {
        texts
            .iter()
            .enumerate()
            .map(|(i, text)| statement(u32::try_from(i).expect("few") + 1, text))
            .collect()
    }

    #[test]
    fn prefixes_cut_at_each_token_boundary_but_the_last() {
        let list = statements(&[
            "SELECT a FROM t;",
            "SELECT a, b -- the end\n;",
            "COMMIT",
            "SELECT 'x\0';",
            "SELECT 'unterminated",
        ]);
        let made = prefixes(&list).expect("prefixes");
        let sqls: Vec<&str> = made.inputs.iter().map(|i| i.sql.as_str()).collect();
        // The second statement's "SELECT" and "SELECT a" are the first's.
        assert_eq!(sqls, ["SELECT", "SELECT a", "SELECT a FROM", "SELECT a,"]);
        assert_eq!((made.statements, made.sources, made.repeats), (5, 3, 2));
        assert_eq!(made.inputs[2].label, "t.sql:1 cut after token 3 of 4 (#2)");
        assert_eq!(made.inputs[3].label, "t.sql:2 cut after token 3 of 4 (#3)");
        assert!(made.inputs.iter().all(|i| i.set == "prefixes"));
        assert!(prefixes(&statements(&["COMMIT;"])).is_err());
    }

    #[test]
    fn a_prefix_under_other_settings_is_kept() {
        let mut list = statements(&["SELECT 'a' || 'b'", "SELECT 'a' || 'b'"]);
        list[1].settings.standard_conforming_strings = false;
        let made = prefixes(&list).expect("prefixes");
        assert_eq!(made.inputs.len(), 6);
        assert_eq!(made.repeats, 0);
        assert!(!made.inputs[5].gucs.standard_conforming_strings);
    }

    #[test]
    fn each_edit_keeps_the_tokens_apart() {
        let st = statement(1, "SELECT a+b FROM t;");
        let source = source(&st).expect("a source");
        assert_eq!(source.tokens.len(), 6);
        let made = |edit, at| edited(&source, edit, at).expect("in range");
        assert_eq!(made(0, 2).as_deref(), Some("SELECT a b FROM t;"));
        assert_eq!(made(1, 2).as_deref(), Some("SELECT a+ +b FROM t;"));
        // The gap between "a" and "+" is empty, so the swap puts a space in it.
        assert_eq!(made(2, 1).as_deref(), Some("SELECT  + a b FROM t;"));
        assert_eq!(made(2, 3).as_deref(), Some("SELECT a+ FROM b  t;"));
    }

    #[test]
    fn an_edit_that_parts_nchar_from_its_string_does_not_hold() {
        let st = statement(1, "SELECT N'x'");
        let source = source(&st).expect("a source");
        let codes: Vec<TokenCode> = source.tokens.iter().map(|t| t.code).collect();
        assert_eq!(codes.len(), 3, "SELECT, NCHAR and the string");
        // Swapping NCHAR and its string makes N a name; repeating NCHAR
        // makes the first N one.
        assert_eq!(edited(&source, 2, 1).expect("in range"), None);
        assert_eq!(edited(&source, 1, 1).expect("in range"), None);
        assert_eq!(
            edited(&source, 0, 1).expect("in range").as_deref(),
            Some("SELECT  'x'")
        );
    }

    #[test]
    fn edits_give_one_input_per_source_with_its_label() {
        let list = statements(&[
            "SELECT a FROM t WHERE b = 1;",
            "INSERT INTO t VALUES (1, 2);",
            "COMMIT;",
            "UPDATE t SET a = 1",
            "SELECT 'unterminated",
        ]);
        let made = edits(&list, 0).expect("edits");
        assert_eq!((made.statements, made.sources), (5, 4));
        assert_eq!(made.inputs.len() + made.none + made.repeats, 4);
        assert_eq!(made.by_edit.iter().sum::<usize>(), made.inputs.len());
        // COMMIT can only be repeated.
        let commit = made
            .inputs
            .iter()
            .find(|i| i.label.starts_with("t.sql:3"))
            .expect("COMMIT's input");
        assert_eq!(commit.sql, "COMMIT COMMIT;");
        assert!(
            commit
                .label
                .ends_with("with token 1 of 1 (\"COMMIT\") repeated (#2)"),
            "{}",
            commit.label
        );
        // The same seed makes the same inputs; another seed, others.
        let texts = |e: &Edits| -> Vec<(String, String)> {
            e.inputs
                .iter()
                .map(|i| (i.label.clone(), i.sql.clone()))
                .collect()
        };
        assert_eq!(texts(&made), texts(&edits(&list, 0).expect("edits")));
        let other: Vec<String> = (1..20)
            .map(|seed| edits(&list, seed).expect("edits").inputs[0].sql.clone())
            .collect();
        assert!(other.iter().any(|sql| *sql != made.inputs[0].sql));
        assert!(edits(&statements(&["SELECT 'unterminated"]), 0).is_err());
    }

    #[test]
    fn every_edit_is_drawn() {
        let texts: Vec<String> = (0..60)
            .map(|i| format!("SELECT a{i}, b FROM t WHERE c = {i};"))
            .collect();
        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
        let made = edits(&statements(&refs), 0).expect("edits");
        assert!(made.by_edit.iter().all(|&n| n > 0), "{:?}", made.by_edit);
        assert_eq!(made.inputs.len(), 60);
    }

    #[test]
    fn a_long_token_is_cut_in_its_label() {
        assert_eq!(shown("FROM"), "\"FROM\"");
        assert_eq!(
            shown("'a string longer than twenty-four characters'"),
            "\"'a string longer than tw...\""
        );
    }
}
