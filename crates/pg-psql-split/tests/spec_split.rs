//! Splitting behaviour taken from psql's documentation and source. All
//! ignored until the splitter exists (M1). UNVERIFIED against psql itself:
//! TODO(M1) confirm with `psql -e` on the regression scripts.

use pg_psql_split::{SplitOptions, Submission, split};

fn sql(script: &str) -> Vec<String> {
    split(script, &SplitOptions::default())
        .into_iter()
        .filter_map(|s| match s {
            Submission::Sql { text, .. } => Some(text),
            _ => None,
        })
        .collect()
}

#[test]
#[ignore = "M1: splitter not implemented"]
fn semicolons_inside_quotes_and_dollar_quotes_do_not_split() {
    assert_eq!(sql("SELECT ';'; SELECT $$;$$;").len(), 2);
}

#[test]
#[ignore = "M1: splitter not implemented"]
fn backslash_semicolon_joins_statements() {
    // `\;` keeps accumulating: one submission containing both statements.
    assert_eq!(sql("SELECT 1\\; SELECT 2;").len(), 1);
}

#[test]
#[ignore = "M1: splitter not implemented"]
fn begin_atomic_bodies_are_not_split() {
    let script =
        "CREATE FUNCTION f() RETURNS int LANGUAGE sql BEGIN ATOMIC SELECT 1; SELECT 2; END;";
    assert_eq!(sql(script).len(), 1);
}
