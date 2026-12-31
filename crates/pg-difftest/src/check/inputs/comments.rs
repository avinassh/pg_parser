//! The `comments` input set: statements of the regression corpus with
//! comments and newlines put between the tokens that parser.c's
//! lookahead filter reads together (TODO.md item 30, decision D120).
//!
//! libpg_query once failed to parse `NOT /* comment */ IN`: its scanner
//! gives the filter comment tokens, which came between the two tokens
//! that the filter pairs. `pg_lexer`'s gives it none, so that bug cannot
//! happen here, but the set costs little, and it also puts comments where
//! scan.l's rules for strings look past white space: after a `U&'...'`
//! string before its `UESCAPE`, and after a string before another string
//! on the next line.
//!
//! ## Joints
//!
//! A *joint* is the place just after a token that the filter reads with
//! the token after it (`base_yylex`, parser.c L111-L320;
//! `pg_lexer::Filter`):
//!
//! * `FORMAT`, `NOT`, `NULLS`, `WITH` and `WITHOUT`, and whatever token
//!   follows, whether or not the filter rewrites the pair;
//! * a Unicode identifier or string (`U&"..."`, `U&'...'`) and the token
//!   after it, and, when that is `UESCAPE`, also `UESCAPE` and the string
//!   after it, which the filter reads as a third token.
//!
//! Each joint has a *kind*, one of [`KINDS`]: the pair that the filter
//! rewrites (`NOT IN` becomes `NOT_LA IN`), or the first token alone when
//! the filter leaves the pair as it is (`NOT`). The joints of a statement
//! are found in `pg_lexer::scan`'s tokens and spans, under the
//! statement's settings.
//!
//! ## The inputs
//!
//! A *source* is a statement of the corpus that `pg_lexer::scan` lexes
//! without an error, that has no NUL and that has a joint. A seeded
//! generator (SplitMix64) makes [`COUNT`] inputs with seed [`SEED`]. Input
//! `i` is a source, under the settings that psql sent it with, with a
//! filler at each of its joints:
//!
//! ```text
//! source = in one input in two, a random source; in the others, a random
//!          kind among those that some source has, then a random source
//!          with a joint of that kind
//! filler = 1 or 2 of: 0 to 2 newlines, then one of COMMENTS;
//!          then 0 to 2 newlines
//! ```
//!
//! ```text
//! SELECT 1 WHERE a NOT IN (1)
//!   ->  SELECT 1 WHERE a NOT
//!       -- a comment
//!       IN (1)
//! ```
//!
//! The kinds of half of the inputs make the pairs that few statements
//! have, such as `U&'...' UESCAPE`, about as common as the rest. Nothing
//! is expected of an input: the oracle judges it, and a filler can change
//! what it means, as when a `--` comment and a newline after a string
//! continue it with the string after them (scan.l's `{quotecontinue}`).
//! An input's label names its statement, its joints and the kind it was
//! chosen for, as in `json.sql:91 with comments at 3 joints, for FORMAT
//! JSON (#4)`. The inputs are a function of the corpus (pinned by its
//! manifest), the seed and the count.

use pg_grammar_tables::TokenCode;
use pg_grammar_tables::active::tok;
use pg_lexer::{Token, scan};

use super::super::{Item, lex_config};
use crate::corpus::{self, Statement};
use crate::rng::Rng;

/// The seed of the inputs.
pub const SEED: u64 = 0;

/// How many inputs the set holds: about as long in `check` as the
/// `sentences-mutations` set takes (decision D120).
pub const COUNT: usize = 16_384;

/// The kinds of joint (module docs), in the order of the filter's table.
pub const KINDS: [&str; 20] = [
    "FORMAT JSON",
    "FORMAT",
    "NOT BETWEEN",
    "NOT IN",
    "NOT LIKE",
    "NOT ILIKE",
    "NOT SIMILAR",
    "NOT",
    "NULLS FIRST",
    "NULLS LAST",
    "NULLS",
    "WITH TIME",
    "WITH ORDINALITY",
    "WITH",
    "WITHOUT TIME",
    "WITHOUT",
    "U&\"...\" UESCAPE",
    "U&\"...\"",
    "U&'...' UESCAPE",
    "U&'...'",
];

/// What a filler's comments are: `--` comments with their newline, and
/// `/* */` comments, nested, empty and over lines.
pub const COMMENTS: [&str; 6] = [
    "-- a comment\n",
    "--\n",
    "/* a comment */",
    "/**/",
    "/* a /* nested */ comment */",
    "/* a comment\nover lines */",
];

/// The set's statements, from the corpus's `statements`, and a line that
/// says what they were made of.
pub fn items(statements: &[Statement], items: &mut Vec<Item>) -> Result<String, String> {
    let made = generate(statements, SEED, COUNT)?;
    let summary = made.summary();
    items.extend(made.inputs.into_iter().map(|input| Item {
        set: "comments",
        label: input.label,
        sql: input.sql,
        gucs: input.gucs,
    }));
    Ok(summary)
}

/// One input of the set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commented {
    pub sql: String,
    pub label: String,
    pub gucs: pg_oracle::Gucs,
    /// The source's text.
    pub source: String,
    /// Where each filler went in `sql`, in order: the joint's kind, and
    /// the filler's range.
    pub fillers: Vec<(usize, std::ops::Range<usize>)>,
    /// The kind the input was chosen for, if it was.
    pub chosen: Option<usize>,
}

/// The inputs, with what was made of the corpus.
#[derive(Debug, Default)]
pub struct Generated {
    pub inputs: Vec<Commented>,
    pub seed: u64,
    /// The corpus's statements, and how many are sources.
    pub statements: usize,
    pub sources: usize,
    /// For each of [`KINDS`], how many sources have a joint of it.
    pub by_kind: [usize; KINDS.len()],
}

impl Generated {
    /// One line: the inputs, their joints, and the sources by kind.
    pub fn summary(&self) -> String {
        let joints: usize = self.inputs.iter().map(|c| c.fillers.len()).sum();
        let kinds: Vec<String> = KINDS
            .iter()
            .zip(self.by_kind)
            .filter(|&(_, n)| n > 0)
            .map(|(kind, n)| format!("{kind} {n}"))
            .collect();
        format!(
            "comments: {} inputs with comments at {joints} joints; seed {}, from {} sources \
             of {} corpus statements, by kind: {}",
            self.inputs.len(),
            self.seed,
            self.sources,
            self.statements,
            kinds.join(", "),
        )
    }
}

/// A statement that an input can be made from.
struct Source<'a> {
    st: &'a Statement,
    /// Its joints: where each is in the text, and its kind.
    joints: Vec<(usize, usize)>,
}

/// `count` inputs, made with `seed` from the sources among `statements`.
pub fn generate(statements: &[Statement], seed: u64, count: usize) -> Result<Generated, String> {
    let sources: Vec<Source<'_>> = statements.iter().filter_map(source).collect();
    if sources.is_empty() {
        return Err("comments: no statement of the corpus has a joint".into());
    }
    // For each kind, the sources with a joint of it.
    let mut with_kind: Vec<Vec<usize>> = vec![Vec::new(); KINDS.len()];
    for (n, source) in sources.iter().enumerate() {
        for &(_, kind) in &source.joints {
            if let Some(list) = with_kind.get_mut(kind) {
                if list.last() != Some(&n) {
                    list.push(n);
                }
            }
        }
    }
    let present: Vec<usize> = (0..KINDS.len())
        .filter(|&k| with_kind.get(k).is_some_and(|l| !l.is_empty()))
        .collect();
    let mut made = Generated {
        seed,
        statements: statements.len(),
        sources: sources.len(),
        ..Generated::default()
    };
    for (n, list) in made.by_kind.iter_mut().zip(&with_kind) {
        *n = list.len();
    }
    let mut rng = Rng::new(seed);
    for i in 0..count {
        let (pick, chosen) = if rng.below(2) == 0 {
            (rng.below(sources.len()), None)
        } else {
            let kind = *present
                .get(rng.below(present.len()))
                .ok_or("comments: a kind out of range")?;
            let list = with_kind.get(kind).ok_or("comments: a kind out of range")?;
            let pick = *list
                .get(rng.below(list.len()))
                .ok_or("comments: a source out of range")?;
            (pick, Some(kind))
        };
        let source = sources.get(pick).ok_or("comments: a source out of range")?;
        made.inputs.push(commented(source, chosen, &mut rng, i)?);
    }
    Ok(made)
}

/// `source` with a filler at each joint.
fn commented(
    source: &Source<'_>,
    chosen: Option<usize>,
    rng: &mut Rng,
    i: usize,
) -> Result<Commented, String> {
    let text = source.st.text.as_str();
    let mut sql = String::with_capacity(text.len() + 32 * source.joints.len());
    let mut fillers = Vec::with_capacity(source.joints.len());
    let mut from = 0;
    for &(at, kind) in &source.joints {
        sql.push_str(text.get(from..at).ok_or("comments: a joint off the text")?);
        let start = sql.len();
        sql.push_str(&filler(rng));
        fillers.push((kind, start..sql.len()));
        from = at;
    }
    sql.push_str(text.get(from..).ok_or("comments: a joint off the text")?);
    let file = source.st.file.rsplit('/').next().unwrap_or(&source.st.file);
    let mut label = format!(
        "{file}:{} with comments at {} joint{}",
        source.st.line,
        fillers.len(),
        if fillers.len() == 1 { "" } else { "s" }
    );
    if let Some(kind) = chosen.and_then(|k| KINDS.get(k)) {
        label.push_str(&format!(", for {kind}"));
    }
    label.push_str(&format!(" (#{i})"));
    Ok(Commented {
        sql,
        label,
        gucs: corpus::gucs(&source.st.settings),
        source: text.to_owned(),
        fillers,
        chosen,
    })
}

/// 1 or 2 of [`COMMENTS`], each after 0 to 2 newlines, then 0 to 2
/// newlines.
fn filler(rng: &mut Rng) -> String {
    let mut s = String::new();
    for _ in 0..1 + rng.below(2) {
        s.push_str(&"\n".repeat(rng.below(3)));
        s.push_str(
            COMMENTS
                .get(rng.below(COMMENTS.len()))
                .copied()
                .unwrap_or("/**/"),
        );
    }
    s.push_str(&"\n".repeat(rng.below(3)));
    s
}

/// `st` as a source, or `None` (module docs).
fn source(st: &Statement) -> Option<Source<'_>> {
    if st.text.contains('\0') {
        return None;
    }
    let scanned = scan(&st.text, lex_config(corpus::gucs(&st.settings))).ok()?;
    let joints = joints(scanned.tokens());
    (!joints.is_empty()).then_some(Source { st, joints })
}

/// The joints of a statement whose tokens are `tokens`: the end of each
/// token that the filter reads with the next one, and the joint's kind,
/// in order.
pub fn joints(tokens: &[Token]) -> Vec<(usize, usize)> {
    let mut joints = Vec::new();
    for (i, pair) in tokens.windows(2).enumerate() {
        let [first, next] = pair else { continue };
        let Some(name) = kind(first.code, next.code) else {
            continue;
        };
        let kind = KINDS.iter().position(|&k| k == name).unwrap_or(0);
        joints.push((first.end as usize, kind));
        // UESCAPE and the string after it: the filter's third token, which
        // it reads only after a Unicode identifier or string (parser.c
        // L253-L269). After NOT or WITH, `uescape` is a name, and the
        // filter reads nothing with the token after it.
        if matches!(first.code, tok::UIDENT | tok::USCONST)
            && next.code == tok::UESCAPE
            && tokens.get(i + 2).is_some()
        {
            joints.push((next.end as usize, kind));
        }
    }
    joints
}

/// The kind of the joint between tokens `first` and `next`, if there is
/// one (module docs).
fn kind(first: TokenCode, next: TokenCode) -> Option<&'static str> {
    Some(match (first, next) {
        (tok::FORMAT, tok::JSON) => "FORMAT JSON",
        (tok::FORMAT, _) => "FORMAT",
        (tok::NOT, tok::BETWEEN) => "NOT BETWEEN",
        (tok::NOT, tok::IN_P) => "NOT IN",
        (tok::NOT, tok::LIKE) => "NOT LIKE",
        (tok::NOT, tok::ILIKE) => "NOT ILIKE",
        (tok::NOT, tok::SIMILAR) => "NOT SIMILAR",
        (tok::NOT, _) => "NOT",
        (tok::NULLS_P, tok::FIRST_P) => "NULLS FIRST",
        (tok::NULLS_P, tok::LAST_P) => "NULLS LAST",
        (tok::NULLS_P, _) => "NULLS",
        (tok::WITH, tok::TIME) => "WITH TIME",
        (tok::WITH, tok::ORDINALITY) => "WITH ORDINALITY",
        (tok::WITH, _) => "WITH",
        (tok::WITHOUT, tok::TIME) => "WITHOUT TIME",
        (tok::WITHOUT, _) => "WITHOUT",
        (tok::UIDENT, tok::UESCAPE) => "U&\"...\" UESCAPE",
        (tok::UIDENT, _) => "U&\"...\"",
        (tok::USCONST, tok::UESCAPE) => "U&'...' UESCAPE",
        (tok::USCONST, _) => "U&'...'",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use pg_lexer::{Filter, LexConfig, Lexer};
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

    /// A statement for each kind, in [`KINDS`] order, and one with two
    /// joints of different kinds.
    const SOURCES: [&str; 21] = [
        "SELECT JSON_OBJECT('a': 1 FORMAT JSON)",
        "COPY t TO STDOUT (FORMAT csv)",
        "SELECT 1 WHERE a NOT BETWEEN 1 AND 2",
        "SELECT 1 WHERE a NOT IN (1, 2)",
        "SELECT 1 WHERE a NOT LIKE 'x'",
        "SELECT 1 WHERE a NOT ILIKE 'x'",
        "SELECT 1 WHERE a NOT SIMILAR TO 'x'",
        "SELECT NOT true",
        "SELECT 1 ORDER BY 1 NULLS FIRST",
        "SELECT 1 ORDER BY 1 NULLS LAST",
        "CREATE UNIQUE INDEX i ON t (a) NULLS DISTINCT",
        "SELECT '1:00'::time WITH TIME ZONE",
        "SELECT * FROM unnest(a) WITH ORDINALITY",
        "WITH x AS (SELECT 1) SELECT * FROM x",
        "SELECT '1:00'::time WITHOUT TIME ZONE",
        "CREATE ROLE r WITHOUT LOGIN",
        "SELECT U&\"d!0061t\" UESCAPE '!' FROM t",
        "SELECT U&\"d\\0061t\" FROM t",
        "SELECT U&'d!0061t' UESCAPE '!'",
        "SELECT U&'d\\0061t' AS x",
        "SELECT 1 WHERE a NOT IN (SELECT b FROM t WITH ORDINALITY)",
    ];

    fn statements() -> Vec<Statement> {
        let mut list: Vec<Statement> = SOURCES
            .iter()
            .enumerate()
            .map(|(i, text)| statement(u32::try_from(i).expect("few") + 1, text))
            .collect();
        // None of these is a source: no joint, a NUL, a scanner error, and
        // NOT at the very end, with no token after it.
        list.push(statement(100, "SELECT 1"));
        list.push(statement(101, "SELECT NOT\0 true"));
        list.push(statement(102, "SELECT NOT 'unterminated"));
        list.push(statement(103, "SELECT NOT"));
        list
    }

    /// The core scanner's tokens of `sql`, as (code, text) pairs.
    fn tokens(sql: &str) -> Vec<(TokenCode, String)> {
        let out = scan(sql, LexConfig::default()).expect("lexes");
        out.tokens()
            .iter()
            .map(|t| (t.code, out.text(t).to_owned()))
            .collect()
    }

    /// The filter's tokens of `sql`, as their codes.
    fn filtered(sql: &str) -> Result<Vec<TokenCode>, String> {
        let mut filter = Filter::new(Lexer::new(sql, LexConfig::default()));
        let mut buf = Vec::new();
        let mut notices = Vec::new();
        let mut codes = Vec::new();
        loop {
            let mut sink = pg_lexer::Sink {
                buf: &mut buf,
                notices: &mut notices,
            };
            let token = filter
                .next_token(&mut sink)
                .map_err(|e| e.message.clone())?;
            if token.code == 0 {
                return Ok(codes);
            }
            codes.push(token.code);
        }
    }

    #[test]
    fn each_kind_of_joint_is_found_after_its_token() {
        let list = statements();
        for (k, st) in list.iter().take(KINDS.len()).enumerate() {
            let source = source(st).unwrap_or_else(|| panic!("{:?} is a source", st.text));
            let kinds: Vec<usize> = source.joints.iter().map(|&(_, k)| k).collect();
            // A UESCAPE pair has a second joint, before its string.
            let expected = if KINDS[k].ends_with("UESCAPE") {
                vec![k, k]
            } else {
                vec![k]
            };
            assert_eq!(kinds, expected, "{:?}", st.text);
            // The joint is just after the token that names its kind.
            let before = st.text[..source.joints[0].0].to_ascii_uppercase();
            let word = KINDS[k].split(' ').next().expect("a word");
            let end = if word.starts_with("U&") {
                &word[word.len() - 1..]
            } else {
                word
            };
            assert!(before.ends_with(end), "{before:?} for {}", KINDS[k]);
        }
        let two = source(&list[KINDS.len()]).expect("a source");
        let names: Vec<&str> = two.joints.iter().map(|&(_, k)| KINDS[k]).collect();
        assert_eq!(names, ["NOT IN", "WITH ORDINALITY"]);
        // After NOT, `uescape` is a name, and the filter reads nothing with
        // the token after it: one joint, after NOT.
        let st = statement(104, "SELECT NOT uescape FROM t");
        let name = source(&st).expect("a source");
        let names: Vec<&str> = name.joints.iter().map(|&(_, k)| KINDS[k]).collect();
        assert_eq!(names, ["NOT"]);
        let sources = list.iter().filter_map(source).count();
        assert_eq!(sources, SOURCES.len());
        assert!(generate(&list[SOURCES.len()..], 0, 1).is_err());
    }

    /// Each input is its source with a filler at each joint and nothing
    /// else, each filler is comments and newlines, and the input lexes
    /// to the source's tokens and filters to its filtered tokens (no
    /// source here has a string before another string).
    #[test]
    fn each_input_is_its_source_with_comments_at_its_joints() {
        let list = statements();
        let made = generate(&list, 7, 600).expect("inputs");
        assert_eq!((made.statements, made.sources), (list.len(), SOURCES.len()));
        assert!(made.by_kind.iter().all(|&n| n >= 1), "{:?}", made.by_kind);
        for c in &made.inputs {
            // Without its fillers, the input is its source.
            let mut rest = String::new();
            let mut from = 0;
            for (_, range) in &c.fillers {
                rest.push_str(&c.sql[from..range.start]);
                let filler = &c.sql[range.clone()];
                let lexed = scan(filler, LexConfig::default()).expect("a filler lexes");
                assert!(lexed.tokens().is_empty(), "{filler:?}");
                assert!(
                    filler.contains("--") || filler.contains("/*"),
                    "{filler:?} has a comment"
                );
                from = range.end;
            }
            rest.push_str(&c.sql[from..]);
            assert_eq!(rest, c.source);
            assert!(SOURCES.contains(&c.source.as_str()), "{:?}", c.source);
            assert_eq!(tokens(&c.sql), tokens(&c.source), "{:?}", c.sql);
            assert_eq!(filtered(&c.sql), filtered(&c.source), "{:?}", c.sql);
            assert!(c.label.starts_with("t.sql:"), "{}", c.label);
        }
        // About half the inputs were chosen for a kind, and every kind
        // was chosen.
        let chosen = made.inputs.iter().filter(|c| c.chosen.is_some()).count();
        assert!((200..=400).contains(&chosen), "{chosen} of 600 chosen");
        for (k, kind) in KINDS.iter().enumerate() {
            assert!(
                made.inputs.iter().any(|c| c.chosen == Some(k)),
                "no input chosen for {kind}"
            );
        }
        // Every comment shows up, with newlines before and after.
        for comment in COMMENTS {
            assert!(
                made.inputs.iter().any(|c| c.sql.contains(comment)),
                "{comment:?}"
            );
        }
        assert!(made.inputs.iter().any(|c| c.sql.contains("NOT\n")));
        assert!(made.inputs.iter().any(|c| c.sql.contains("*/\n\n IN")));
    }

    /// A `--` comment and a newline between two strings continue the
    /// first with the second, as scan.l's `{quotecontinue}` does, and a
    /// `/* */` comment does not: an input can mean something else than
    /// its source, and the oracle judges it.
    #[test]
    fn a_comment_before_a_newline_can_continue_a_string() {
        let continued = tokens("SELECT U&'a' -- a comment\n'b'");
        assert_eq!(continued.len(), 2, "{continued:?}");
        let apart = tokens("SELECT U&'a' /* a comment */\n'b'");
        assert_eq!(apart.len(), 3, "{apart:?}");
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
            summary.starts_with("comments: 50 inputs with comments at "),
            "{summary}"
        );
        assert!(
            summary.contains("seed 3, from 21 sources of 25 corpus statements, by kind: FORMAT JSON 1, FORMAT 1, NOT BETWEEN 1, NOT IN 2,"),
            "{summary}"
        );
        let labelled = a
            .inputs
            .iter()
            .find(|c| c.chosen.is_some())
            .expect("a chosen input");
        assert!(labelled.label.contains(", for "), "{}", labelled.label);
    }
}
