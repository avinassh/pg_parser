//! `--set operands`: each form of an expression, in parentheses, in each
//! place that takes any expression.
//!
//! `rules`, `actions` and `contexts` write nearly every operand as `$1`,
//! which never needs parentheses as one, so a printer that leaves out the
//! pair that another operand needs prints nearly all of them as it should.
//!
//! ## Forms and places
//!
//! A *form* is a text of a rule whose nonterminal can stand alone for an
//! `a_expr` or a `b_expr`, and a *place* is where a rule has a `$1` that
//! is an expression. Both come from the statements of `rules` and
//! `accepted`. A rule has a form, and a place at each such position, for
//! each choice of the parts of it that are left out: `( $1 )` and `( $1 )
//! . x` are of one rule, and give two forms and two places. The rules of
//! the keyword lists give no form, since a column called `abort` is no
//! other form than `x`. Two more forms are constants below zero, which
//! gram.y's action makes of a minus and a constant (`doNegate`, gram.y
//! L19153-L19188).
//!
//! ## Statements
//!
//! ```text
//! each form F in each place                       select ( not $1 ) + $1
//! each F at the right end of each form P that
//!   ends with an operand, P at the left end of
//!   a form                                        select ( $1 * ( not $1 ) ) + $1
//! the same with left and right swapped            select $1 + ( ( $1 < $1 ) * $1 )
//! ```
//!
//! In the last two, F has a neighbour two levels up: a text without
//! either pair has the `not` take the `+` too. The forms around P take
//! turns, one for each pair of an F and a P.
//!
//! What this leaves out: the other forms around P, and the only column of a
//! PL/pgSQL expression. [`WITHOUT`] has each position of gram.y that takes
//! an expression and is no place, and why, by its rule's whole signature.
//! The set is refused if another one is none, as one that a new major adds
//! may be, and if one of its positions takes no expression: an exception
//! that explains nothing.

use std::collections::HashSet;
use std::fmt::Write as _;

use pg_grammar_tables::RuleId;
use pg_parser::Parser;

use super::generate::{Generator, Sentence, Target, dedup};
use super::source::{
    Piece, Source, check_places, makes_a_name, parses, pieces, rules_and_accepted, symbols,
};

/// The positions of gram.y that take an expression, and are no place: a
/// rule's signature, and the positions in it. One that takes no expression
/// fails the set, as one with a place does.
const WITHOUT: [(&str, &[u16]); 8] = [
    // PostgreSQL accepts no statement with one of these rules.
    (
        "CreateAssertionStmt: CREATE ASSERTION any_name CHECK '(' a_expr ')' ConstraintAttributeSpec",
        &[5],
    ),
    (
        "limit_clause: LIMIT select_limit_value ',' select_offset_value",
        &[1, 3],
    ),
    // JSON_TABLE's path is a string constant.
    (
        "json_table: JSON_TABLE '(' json_value_expr ',' a_expr json_table_path_name_opt json_passing_clause_opt COLUMNS '(' json_table_column_definition_list ')' json_on_error_clause_opt ')'",
        &[4],
    ),
    // The lookahead filter gives NOT_LA only before BETWEEN, IN, LIKE,
    // ILIKE and SIMILAR, not before a parenthesis.
    ("a_expr: NOT_LA a_expr", &[1]),
    // Only OVERLAPS takes this ROW, and each of its rows has two
    // expressions.
    ("row: ROW '(' expr_list ')'", &[2]),
    // The only column of a PL/pgSQL expression, which no statement by hand
    // is.
    ("parse_toplevel: MODE_PLPGSQL_EXPR PLpgSQL_Expr", &[1]),
    (
        "PLpgSQL_Expr: opt_distinct_clause opt_target_list from_clause where_clause group_clause having_clause window_clause opt_sort_clause opt_select_limit opt_for_locking_clause",
        &[1],
    ),
    (
        "PLAssignStmt: plassign_target opt_indirection plassign_equals PLpgSQL_Expr",
        &[3],
    ),
];

/// The statements, and what they are made of.
#[derive(Default)]
pub struct Operands {
    pub sentences: Vec<Sentence>,
    pub forms: usize,
    pub places: usize,
    /// Where the places are: rules, and positions in them.
    pub positions: HashSet<(RuleId, u16)>,
}

/// A form of a rule, or a statement that has a place of it, with the token
/// that a form replaces and, of a place, its position in the rule.
#[derive(Clone, Copy)]
struct Text<'s> {
    rule: RuleId,
    pieces: &'s [Piece],
    at: usize,
    position: u16,
}

pub fn generate(g: &Generator<'_>) -> Result<Operands, String> {
    let out = operands(g, &rules_and_accepted(g)?)?;
    let [c_expr] = symbols(g.automaton(), ["c_expr"])?;
    check_places(g, &[(c_expr, &out.positions)], &WITHOUT)?;
    Ok(out)
}

/// The set made of the forms and places of `sources`.
fn operands(g: &Generator<'_>, sources: &[Source]) -> Result<Operands, String> {
    let a = g.automaton();
    let [param, iconst, fconst, minus, open, close, select] = symbols(
        a,
        ["PARAM", "ICONST", "FCONST", "'-'", "'('", "')'", "SELECT"],
    )?;
    let (mut forms, places) = forms_and_places(g, sources)?;
    let negated = [iconst, fconst].map(|constant| pieces(&[minus, constant]));
    if let Some(&form) = forms.iter().find(|f| f.pieces == pieces(&[minus, param])) {
        forms.extend(negated.iter().map(|pieces| Text { pieces, ..form }));
    }
    let mut out = Operands {
        forms: forms.len(),
        places: places.len(),
        positions: places.iter().map(|p| (p.rule, p.position)).collect(),
        ..Operands::default()
    };

    let around = pieces(&[open, close]);
    let put = |text: &Text<'_>, operand: &[Piece]| {
        let (before, after) = (&text.pieces[..text.at], &text.pieces[text.at + 1..]);
        [before, &around[..1], operand, &around[1..], after].concat()
    };
    let mut add = |form: &Text<'_>, holder: &Text<'_>, pieces: Vec<Piece>| {
        let target = Target::Operand(form.rule, holder.rule);
        out.sentences.push(Source { target, pieces }.sentence(g));
    };
    for place in &places {
        for form in &forms {
            add(form, place, put(place, form.pieces));
        }
    }
    // The forms with an operand at the left end, or at the right one.
    let ended = |right: bool| -> Vec<Text<'_>> {
        let long = forms.iter().filter(|f| f.pieces.len() > 1);
        long.map(|f| Text {
            at: if right { f.pieces.len() - 1 } else { 0 },
            ..*f
        })
        .filter(|f| f.pieces[f.at].kind == param)
        .collect()
    };
    let (left, right) = (ended(false), ended(true));
    for (parents, others) in [(&right, &left), (&left, &right)] {
        for (p, parent) in parents.iter().enumerate() {
            for (form, other) in forms.iter().zip(others.iter().cycle().skip(p)) {
                let mut whole = pieces(&[select]);
                whole.extend(put(other, &put(parent, form.pieces)));
                add(form, parent, whole);
            }
        }
    }
    dedup(&mut out.sentences);
    Ok(out)
}

/// The forms and the places of `sources`, each once (module docs).
fn forms_and_places<'s>(
    g: &Generator<'_>,
    sources: &'s [Source],
) -> Result<(Vec<Text<'s>>, Vec<Text<'s>>), String> {
    let a = g.automaton();
    let [a_expr, b_expr, c_expr, param] = symbols(a, ["a_expr", "b_expr", "c_expr", "PARAM"])?;
    let expressions = [a_expr, b_expr].map(|s| g.yields().alone(a, s)).concat();
    let is_name = makes_a_name(a)?;
    let mut parser = Parser::new();
    let (mut forms, mut places): (Vec<Text<'_>>, Vec<Text<'_>>) = Default::default();
    let mut seen = HashSet::new();
    for source in sources {
        let pieces = source.pieces.as_slice();
        let Some(e) = g.derivation(&source.tokens()) else {
            continue;
        };
        if !parses(&mut parser, &source.sentence(g)) {
            continue;
        }
        for (n, node) in e.nodes.iter().enumerate() {
            let (rule, pieces) = (node.rule, &pieces[node.start..node.end]);
            if expressions.contains(&a.lhs(rule))
                && !is_name[usize::from(rule)]
                && seen.insert((rule, None, e.filled(a, n)))
                && forms.iter().all(|f| f.pieces != pieces)
            {
                forms.push(Text {
                    rule,
                    pieces,
                    at: 0,
                    position: 0,
                });
            }
        }
        for at in (0..pieces.len()).filter(|&at| pieces[at].kind == param) {
            // The `$1` that PL/pgSQL assigns to is no expression.
            let taker = e.nodes.iter().rfind(|n| (n.start..n.end).contains(&at));
            let Some((n, position)) = e
                .place(a, at)
                .filter(|_| taker.is_some_and(|n| a.lhs(n.rule) == c_expr))
            else {
                continue;
            };
            let rule = e.nodes[n].rule;
            if seen.insert((rule, Some(position), e.filled(a, n))) {
                places.push(Text {
                    rule,
                    pieces,
                    at,
                    position,
                });
            }
        }
    }
    Ok((forms, places))
}

/// The generation summary.
pub fn summarize(m: &Operands, out: &mut String) {
    let _ = writeln!(
        out,
        "sentences (operands): {} statements of {} forms of an expression in {} places",
        m.sentences.len(),
        m.forms,
        m.places
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sentences::fixture::{gram_y, rules};
    use crate::sentences::source::{fixture, sources};

    #[test]
    fn each_form_stands_in_each_place() {
        let g = Generator::new(gram_y()).expect("a generator");
        let sources = fixture(&[
            "select $1 * $1",
            "select not $1",
            "select - $1",
            "select x",
            "delete from x where $1",
        ]);
        let m = operands(&g, &sources).expect("a set");
        // `$1 * $1`, `$1`, `not $1`, `- $1`, `x` and two constants; the
        // operands of `*`, `not`, `-` and WHERE.
        assert_eq!((m.forms, m.places), (7, 5));
        let texts: Vec<&str> = m.sentences.iter().map(|s| s.sql.as_str()).collect();
        let once: HashSet<&&str> = texts.iter().collect();
        assert_eq!(once.len(), texts.len(), "each text once");
        for sql in [
            "select ( $1 * $1 ) * $1",
            "select $1 * ( not $1 )",
            "select not ( - $1 )",
            "select - ( - 1 )",
            "select ( - 1.5 ) * $1",
            "delete from x where ( not $1 )",
            // A form at the right end of one at the left end of another,
            // and the reverse.
            "select ( $1 * ( not $1 ) ) * $1",
            "select - ( ( not $1 ) * $1 )",
        ] {
            assert!(texts.contains(&sql), "{sql}: {texts:#?}");
        }
        let again = operands(&g, &sources).expect("a set");
        assert!(again.sentences.iter().map(|s| &s.sql).eq(&texts));
    }

    #[test]
    fn each_position_that_takes_an_expression_has_a_place() {
        let g = Generator::new(gram_y()).expect("a generator");
        generate(&g).expect("the set");
        // Without the statements by hand, some have none.
        let rules = operands(&g, &sources(&rules().sentences)).expect("a set");
        let [c_expr] = symbols(g.automaton(), ["c_expr"]).expect("c_expr");
        let e = check_places(&g, &[(c_expr, &rules.positions)], &WITHOUT).expect_err("a gap");
        let gap = "c_expr: position 0 of `position_list: b_expr IN_P b_expr` has no place";
        assert!(e.contains(gap), "{e}");
    }
}
