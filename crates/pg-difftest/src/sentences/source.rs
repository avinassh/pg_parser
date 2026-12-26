//! `--set accepted`: statements written by hand.
//!
//! `rules` has a statement for each rule of gram.y, but an action rejects
//! some of them, such as `create group x x`, whose role option is no
//! option's name. No tree of the set then shows what the rule builds.
//! `crates/pg-difftest/inputs/accepted.txt` has a statement that
//! PostgreSQL accepts for each such rule, and says for which there is
//! none. It also has statements for names and operands that the other sets
//! may lack. Its format is that of recognizer.txt, without settings.

use std::fmt::Write as _;

use pg_lexer::dump::read_quoted;

use super::automaton::Automaton;
use super::derive::Machine;
use super::generate::{Sentence, Target};
use super::mutate::filtered_kinds;
use super::render::Mode;
use crate::paths;

/// The statements written by hand, from the root of the workspace.
const ACCEPTED: &str = "crates/pg-difftest/inputs/accepted.txt";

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

/// The summary of the set `accepted`.
pub fn summarize(sentences: &[Sentence], out: &mut String) {
    let rejected = sentences.iter().filter(|s| !s.accept).count();
    let _ = writeln!(
        out,
        "sentences (accepted): {} statements of {ACCEPTED}, {rejected} the automaton rejects",
        sentences.len()
    );
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use pg_grammar_tables::RuleId;
    use pg_parser::{ParseOptions, Parser};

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

    /// Whether `Parser::parse` accepts a sentence that the tables accept: an
    /// action may reject it.
    fn parses(parser: &mut Parser, s: &Sentence) -> bool {
        let options = ParseOptions {
            mode: s.mode.parse_mode(),
            ..ParseOptions::default()
        };
        parser
            .parse(&s.sql, &options)
            .map(|out| parser.recycle(out))
            .is_ok()
    }
}
