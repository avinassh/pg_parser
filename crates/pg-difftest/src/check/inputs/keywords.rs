//! The `keywords` input set: every keyword in every position of its
//! category, one statement per keyword pair that `coverage` counts
//! ([`pg_parser::coverage::keyword_pairs`]): a rule that reduces a
//! keyword to its category (`unreserved_keyword: ABORT_P`) with a rule
//! that uses the category (`ColId: unreserved_keyword`). Each rule that
//! uses a category has a statement that puts a word where that rule
//! reduces it, and the set has that statement once for each keyword of
//! the category (decision D66):
//!
//! ```text
//! ColId: unreserved_keyword, ABORT_P   ->  SELECT 1 FROM t AS abort
//! ColLabel: reserved_keyword, SELECT   ->  SELECT 1 AS select
//! def_arg: reserved_keyword, ALL       ->  CREATE TYPE t (x = all)
//! ```
//!
//! The statements carry no expected result: the oracle judges each one.
//! The keywords of a category all take the category's place, except
//! where a keyword also starts something else there, and `coverage`
//! lists the pairs that no statement shows.

use std::collections::HashMap;

use pg_grammar_tables::Grammar;
use pg_grammar_tables::active::Pg18;
use pg_oracle::Gucs;

use super::super::Item;

/// The statement for each rule that uses a keyword category, by the
/// rule's left side; `{}` stands for the keyword. The places are gram.y's:
/// `alias_clause` (`AS ColId`), `GenericType` after `::`, `var_value` of
/// `SET`, `target_el` (`AS ColLabel` and a bare label), `def_elem` of a
/// `definition`, `operator_def_elem` and `function_with_argtypes`.
const TEMPLATES: [(&str, &str); 8] = [
    ("ColId", "SELECT 1 FROM t AS {}"),
    ("type_function_name", "SELECT 1::{}"),
    ("NonReservedWord", "SET x = {}"),
    ("ColLabel", "SELECT 1 AS {}"),
    ("BareColLabel", "SELECT 1 {}"),
    ("def_arg", "CREATE TYPE t (x = {})"),
    (
        "operator_def_arg",
        "ALTER OPERATOR = (int, int) SET (x = {})",
    ),
    ("function_with_argtypes", "DROP FUNCTION {}"),
];

/// The set's statements, in the order of the pairs.
pub fn items(items: &mut Vec<Item>) -> Result<(), String> {
    let words: HashMap<String, &str> = pg_lexer::keywords::all()
        .iter()
        .map(|k| (Pg18::token_name(k.token).into_owned(), k.name))
        .collect();
    let sides = |rule: u16| Pg18::rule_signature(rule).split_once(": ");
    for (keyword, user) in pg_parser::coverage::keyword_pairs() {
        let (Some((_, token)), Some((lhs, _))) = (sides(keyword), sides(user)) else {
            return Err(format!("keyword pair ({keyword}, {user}): not two rules"));
        };
        let template = TEMPLATES
            .iter()
            .find(|&&(rule, _)| rule == lhs)
            .map(|&(_, template)| template)
            .ok_or_else(|| {
                format!(
                    "{}: no statement in the keywords set's templates",
                    Pg18::rule_signature(user)
                )
            })?;
        let word = words
            .get(token)
            .ok_or_else(|| format!("{token}: not a keyword of kwlist.h"))?;
        items.push(Item {
            set: "keywords",
            label: format!("{token} as {lhs}"),
            sql: template.replace("{}", word),
            gucs: Gucs::default(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_pair_has_a_statement() {
        let mut items = Vec::new();
        super::items(&mut items).expect("every rule has a template");
        assert_eq!(items.len(), pg_parser::coverage::keyword_pairs().len());
        let sql = |label: &str| {
            items
                .iter()
                .find(|item| item.label == label)
                .map(|item| item.sql.as_str())
        };
        assert_eq!(sql("ABORT_P as ColId"), Some("SELECT 1 FROM t AS abort"));
        assert_eq!(sql("SELECT as ColLabel"), Some("SELECT 1 AS select"));
        assert_eq!(sql("ALL as def_arg"), Some("CREATE TYPE t (x = all)"));
        assert_eq!(
            sql("LEFT as function_with_argtypes"),
            Some("DROP FUNCTION left")
        );
        assert_eq!(sql("ABORT_P as BareColLabel"), Some("SELECT 1 abort"));
    }
}
