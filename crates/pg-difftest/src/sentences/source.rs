//! The statements that the sets `spellings`, `operands` and `chains` write
//! again, and the set `accepted`, those of them written by hand.
//!
//! `rules` has a statement for each rule of gram.y, but an action rejects
//! some of them, such as `create group x x`, whose role option is no
//! option's name. No tree of the set then shows what the rule builds.
//! `crates/pg-difftest/inputs/accepted.txt` has a statement that
//! PostgreSQL accepts for each such rule, and says for which there is
//! none. It also has statements for names and operands that the other sets
//! may lack, and for mistakes of a printer that no other statement shows.
//! Its format is that of recognizer.txt, without settings.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::rc::Rc;

use pg_grammar_tables::{RuleId, SymbolKind};
use pg_lexer::LexConfig;
use pg_lexer::dump::read_quoted;
use pg_parser::{ParseOptions, Parser};

use super::automaton::Automaton;
use super::derive::Machine;
use super::generate::{Generator, Sentence, Set, Target};
use super::mutate::filtered_kinds;
use super::render::Mode;
use crate::paths;
use crate::reduce::tree;

/// The statements written by hand, from the root of the workspace.
const ACCEPTED: &str = "crates/pg-difftest/inputs/accepted.txt";

/// A statement as tokens, each of which can be replaced.
#[derive(Clone, Debug)]
pub struct Source {
    /// What the statement was made for.
    pub target: Target,
    /// A mode token first if there is one.
    pub pieces: Vec<Piece>,
}

/// A token of a [`Source`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub kind: SymbolKind,
    /// Its text, where that is not the renderer's.
    pub text: Option<Rc<str>>,
}

/// The statements of `inputs/accepted.txt`.
pub fn accepted(a: &Automaton) -> Result<Vec<Sentence>, String> {
    let path = paths::workspace_root()?.join(ACCEPTED);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    by_hand(a, &text)
}

/// The statements of a text in the format of `inputs/accepted.txt`.
fn by_hand(a: &Automaton, text: &str) -> Result<Vec<Sentence>, String> {
    let mut out = Vec::new();
    for (line, input) in (1u32..).zip(text.lines()) {
        if input.starts_with('#') || input.trim().is_empty() {
            continue;
        }
        let at = |e: &str| format!("{ACCEPTED}:{line}: {e}");
        let quoted = input.strip_prefix("INPUT ").ok_or(at("expected INPUT"))?;
        let (sql, rest) = read_quoted(quoted).map_err(|e| at(&e))?;
        if !rest.is_empty() {
            return Err(at(&format!("trailing text {rest:?}")));
        }
        let sql = String::from_utf8(sql).map_err(|e| at(&e.to_string()))?;
        let tokens = filtered_kinds(&sql).ok_or(at("not lexed"))?;
        out.push(Sentence {
            target: Target::Accepted(line),
            accept: Machine::new(a).run(&tokens),
            tokens,
            mode: Mode::Default,
            sql,
            variant: None,
        });
    }
    Ok(out)
}

/// The statements of `rules` and `accepted` that the tables accept, those
/// of `accepted` in their own spelling.
pub fn rules_and_accepted(g: &Generator<'_>) -> Result<Vec<Source>, String> {
    let mut out = sources(&g.generate(Set::Rules).sentences);
    for sentence in accepted(g.automaton())? {
        for mut source in sources(std::slice::from_ref(&sentence)) {
            let own = tree::tokens(&sentence.sql, LexConfig::default()).list;
            if own.len() != source.pieces.len() {
                return Err(format!("{:?}: the filter joins tokens", sentence.sql));
            }
            for (piece, token) in source.pieces.iter_mut().zip(own) {
                piece.text = Some(sentence.sql[token.span.start..token.span.end].into());
            }
            out.push(source);
        }
    }
    Ok(out)
}

/// The sentences that the tables accept, each token in its default
/// spelling.
pub fn sources(sentences: &[Sentence]) -> Vec<Source> {
    let accepted = sentences.iter().filter(|s| s.accept && s.variant.is_none());
    accepted
        .map(|s| Source {
            target: s.target,
            pieces: pieces(&s.tokens),
        })
        .collect()
}

/// Tokens in their default spelling.
pub fn pieces(tokens: &[SymbolKind]) -> Vec<Piece> {
    let piece = |&kind| Piece { kind, text: None };
    tokens.iter().map(piece).collect()
}

impl Source {
    /// The statement's tokens.
    pub fn tokens(&self) -> Vec<SymbolKind> {
        self.pieces.iter().map(|p| p.kind).collect()
    }

    /// The statement as one of a set, its tokens joined by spaces.
    pub fn sentence(&self, g: &Generator<'_>) -> Sentence {
        let r = g.renderer();
        let tokens = self.tokens();
        let texts = self.pieces.iter();
        let texts = texts.filter_map(|p| p.text.as_deref().or(r.text(p.kind)));
        Sentence {
            target: self.target,
            mode: r.mode(&tokens).0,
            tokens,
            sql: texts.collect::<Vec<_>>().join(" "),
            accept: true,
            variant: None,
        }
    }
}

/// Whether `Parser::parse` accepts a sentence that the tables accept: an
/// action may reject it.
pub fn parses(parser: &mut Parser, s: &Sentence) -> bool {
    let options = ParseOptions {
        mode: s.mode.parse_mode(),
        ..ParseOptions::default()
    };
    parser
        .parse(&s.sql, &options)
        .map(|out| parser.recycle(out))
        .is_ok()
}

/// The symbols of gram.y with these names.
pub fn symbols<const N: usize>(a: &Automaton, names: [&str; N]) -> Result<[SymbolKind; N], String> {
    let mut out = [0; N];
    for (symbol, name) in out.iter_mut().zip(names) {
        let found = a.symbol(name);
        *symbol = found.ok_or_else(|| format!("gram.y has no symbol {name}"))?;
    }
    Ok(out)
}

/// By rule number, whether the rule makes a name of one token: the rules
/// of the keyword lists, and those that take a list or an IDENT alone.
pub fn makes_a_name(a: &Automaton) -> Result<Vec<bool>, String> {
    let [ident, lists @ ..] = symbols(
        a,
        [
            "IDENT",
            "unreserved_keyword",
            "col_name_keyword",
            "type_func_name_keyword",
            "reserved_keyword",
            "bare_label_keyword",
        ],
    )?;
    let of_name = |r: RuleId| match a.rhs(r) {
        [x] => *x == ident || lists.contains(x) || lists.contains(&a.lhs(r)),
        _ => false,
    };
    Ok((0..=a.nrules()).map(|r| r > 0 && of_name(r)).collect())
}

/// Checks that each position that can hold one of the symbols and nothing
/// else, in a rule of gram.y with more than one symbol, is either in that
/// symbol's places or in `without`, which has a rule's signature and
/// positions in it, and that each of these positions can hold one of the
/// symbols: an exception that explains nothing is an error too. A position
/// that a later major adds may need a statement in `inputs/accepted.txt`.
pub fn check_places(
    g: &Generator<'_>,
    places: &[(SymbolKind, &HashSet<(RuleId, u16)>)],
    without: &[(&str, &[u16])],
) -> Result<(), String> {
    let a = g.automaton();
    let mut wrong = Vec::new();
    // The entries of `without`, by index, and positions that hold a symbol.
    let mut explained = HashSet::new();
    for rule in (2..=a.nrules()).filter(|&r| a.rhs(r).len() > 1) {
        let signature = a.signature(rule);
        let entry = without.iter().enumerate().find(|(_, w)| w.0 == signature);
        for (at, &x) in (0..).zip(a.rhs(rule)) {
            let alone = g.yields().alone(a, x);
            let listed = entry.filter(|(_, w)| w.1.contains(&at)).map(|(i, _)| i);
            for &(symbol, places) in places {
                if !alone.contains(&symbol) {
                    continue;
                }
                if let Some(i) = listed {
                    explained.insert((i, at));
                }
                let has = places.contains(&(rule, at));
                if has == listed.is_some() {
                    let how = if has {
                        "a place, but is listed"
                    } else {
                        "no place"
                    };
                    let name = a.name(symbol);
                    wrong.push(format!("{name}: position {at} of `{signature}` has {how}"));
                }
            }
        }
    }
    for (i, (signature, positions)) in without.iter().enumerate() {
        for &at in positions
            .iter()
            .filter(|&&at| !explained.contains(&(i, at)))
        {
            wrong.push(format!(
                "position {at} of `{signature}` is listed, but explains nothing"
            ));
        }
    }
    if wrong.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{}. A position without a place needs a statement in {ACCEPTED}",
        wrong.join("; ")
    ))
}

/// The summary of the set `accepted`.
pub fn summarize(sentences: &[Sentence], out: &mut String) {
    let rejected = sentences.iter().filter(|s| !s.accept).count();
    let _ = writeln!(
        out,
        "sentences (accepted): {} statements of {ACCEPTED}, {rejected} the automaton rejects",
        sentences.len()
    );
}

/// Statements for the sets' tests, each token in its default spelling.
#[cfg(test)]
pub fn fixture(statements: &[&str]) -> Vec<Source> {
    let source = |sql: &&str| Source {
        target: Target::Rule(1),
        pieces: pieces(&filtered_kinds(sql).expect("tokens")),
    };
    statements.iter().map(source).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sentences::fixture::{gram_y, rules};

    /// The rules that no statement PostgreSQL accepts reduces, as
    /// accepted.txt says at its end.
    const NEVER: [&str; 12] = [
        "a_expr: UNIQUE opt_unique_null_treatment select_with_parens",
        "AlterEnumStmt: ALTER TYPE_P any_name DROP VALUE_P Sconst",
        "AlterOptRoleElem: UNENCRYPTED PASSWORD Sconst",
        "create_extension_opt_item: FROM NonReservedWord_or_Sconst",
        "CreateAssertionStmt: CREATE ASSERTION any_name CHECK '(' a_expr ')' ConstraintAttributeSpec",
        "key_match: MATCH PARTIAL",
        "limit_clause: LIMIT select_limit_value ',' select_offset_value",
        "oper_argtypes: '(' Typename ')'",
        "opt_with: WITH_LA",
        "row: ROW '(' ')'",
        "set_rest_more: CATALOG_P Sconst",
        "stmt: CreateAssertionStmt",
    ];

    #[test]
    fn a_rule_whose_sentence_an_action_rejects_has_a_statement_by_hand() {
        let a = gram_y();
        let mut parser = Parser::new();
        let mut split = |sentences: &[Sentence]| -> (Vec<Sentence>, Vec<Sentence>) {
            let sentences = sentences.iter().cloned();
            sentences.partition(|s| s.accept && parses(&mut parser, s))
        };
        let reduced = |sentences: &[Sentence]| -> HashSet<RuleId> {
            let rules = |s: &Sentence| {
                let mut m = Machine::new(a);
                m.run(&s.tokens);
                m.reductions
            };
            sentences.iter().flat_map(rules).collect()
        };

        let (accepted, rejected) = split(&accepted(a).expect("accepted.txt"));
        // PostgreSQL 18 has no rule for ALL TABLES, ALL SEQUENCES.
        assert_eq!(rejected.len(), usize::from(cfg!(feature = "pg18")));
        let by_hand = reduced(&accepted);
        let (accepted, rejected) = split(&rules().sentences);
        let derived = reduced(&accepted);
        let without: Vec<Target> = rejected.iter().map(|s| s.target).collect();
        let mut never: Vec<String> = (2..=a.nrules())
            .filter(|r| !by_hand.contains(r))
            .filter(|&r| !derived.contains(&r) || without.contains(&Target::Rule(r)))
            .map(|r| a.signature(r))
            .collect();
        never.sort_by_key(|s| s.to_lowercase());
        assert_eq!(never, NEVER);
    }

    #[test]
    fn an_exception_that_explains_nothing_is_an_error() {
        let g = Generator::new(gram_y()).expect("a generator");
        let [c_expr] = symbols(g.automaton(), ["c_expr"]).expect("c_expr");
        let places = HashSet::new();
        let without: &[(&str, &[u16])] = &[
            // The start of a signature is none.
            ("a_expr: NOT_LA", &[1]),
            // NOT_LA takes no expression.
            ("a_expr: NOT_LA a_expr", &[0, 1]),
        ];
        let e = check_places(&g, &[(c_expr, &places)], without).expect_err("errors");
        for wrong in [
            "position 1 of `a_expr: NOT_LA` is listed, but explains nothing",
            "position 0 of `a_expr: NOT_LA a_expr` is listed, but explains nothing",
            // Not listed, and so without a place.
            "c_expr: position 1 of `a_expr: '+' a_expr` has no place",
        ] {
            assert!(e.contains(wrong), "{wrong}");
        }
        assert!(!e.contains("of `a_expr: NOT_LA a_expr` has no place"));
        assert!(!e.contains("position 1 of `a_expr: NOT_LA a_expr` is listed"));
    }

    #[test]
    fn a_statement_by_hand_keeps_its_own_words() {
        let g = Generator::new(gram_y()).expect("a generator");
        let sources = rules_and_accepted(&g).expect("sources");
        let texts: Vec<String> = sources.iter().map(|s| s.sentence(&g).sql).collect();
        assert_eq!(texts[0], rules().sentences[0].sql);
        for sql in [
            "SELECT a [ 1 : =@ b ] FROM t",
            "ALTER ROLE app CREATEDB NOLOGIN",
        ] {
            assert!(texts.iter().any(|t| t == sql), "{sql}");
        }
    }

    #[test]
    fn a_line_that_is_no_input_is_an_error() {
        let read = |text: &str| by_hand(gram_y(), text);
        let one = read("# a comment\n\nINPUT \"select x\"\n").expect("a statement");
        assert_eq!(one[0].sql, "select x");
        assert_eq!(one[0].target, Target::Accepted(3));
        for (text, error) in [
            ("\nselect x", ":2: expected INPUT"),
            ("INPUT select x", ":1: "),
            ("INPUT \"select 'x\"", ":1: not lexed"),
            // The format has no settings.
            ("INPUT \"select x\" backslash_quote=on", ":1: trailing text"),
        ] {
            let e = read(text).expect_err(text);
            assert!(e.starts_with(&format!("{ACCEPTED}{error}")), "{e}");
        }
    }
}
