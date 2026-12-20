//! Where two node texts part, said as a path through the tree.

use std::fmt::Write as _;

use crate::token::{Token, Tokens, show};

/// Where `actual` first differs from `expected`, or `None` if they are the
/// same text. Meant for level L2 reports: the oracle's text is `expected`.
///
/// The answer is a path through the expected tree to the first tokens that
/// differ, and those tokens, expected first:
///
/// ```text
/// [0] {RAWSTMT :stmt {SELECTSTMT :targetList[0] {RESTARGET :val {A_CONST :location: 7 != 8
/// ```
///
/// * `{LABEL` for each node entered, followed by ` :field` while one of its
///   fields is being read;
/// * `[i]` for element `i` of a list: at the start for the top-level list
///   (the statement), right after the field name for a list field
///   (`:targetList[0]`), and after the outer index for a list in a list
///   (`:valuesLists[0][1]`);
/// * `: expected != actual`, where a `{` is shown with its label, the end
///   of a text is `<end>`, and long tokens are shortened.
///
/// Tokens are `pg_strtok`'s, so this needs no tree and no metadata. When
/// the tokens agree but the spacing between them does not, the answer says
/// so: `[1]: spacing " " != "  " before 2`.
///
/// ```
/// use pg_node_text::first_difference;
///
/// let expected = "({RAWSTMT :stmt {A_CONST :val 1 :location 7} :stmt_location 0})";
/// let actual = "({RAWSTMT :stmt {A_CONST :val 1 :location 8} :stmt_location 0})";
/// assert_eq!(
///     first_difference(expected, actual).as_deref(),
///     Some("[0] {RAWSTMT :stmt {A_CONST :location: 7 != 8"),
/// );
/// assert_eq!(first_difference(expected, expected), None);
/// ```
pub fn first_difference(expected: &str, actual: &str) -> Option<String> {
    let mut e = Tokens::new(expected.as_bytes());
    let mut a = Tokens::new(actual.as_bytes());
    let mut path = Path::default();
    loop {
        let (e_from, a_from) = (e.pos(), a.pos());
        let (te, ta) = (e.next(), a.next());
        let (te, ta) = match (te, ta) {
            (Some(te), Some(ta)) if te.bytes == ta.bytes => (te, ta),
            (None, None) => {
                // Same tokens; what is left can only be spacing, or bytes
                // after a NUL, where pg_strtok stops.
                let (rest_e, rest_a) =
                    (&expected.as_bytes()[e_from..], &actual.as_bytes()[a_from..]);
                return (rest_e != rest_a).then(|| {
                    path.say(&format!(
                        "after the last token: {:?} != {:?}",
                        show(rest_e),
                        show(rest_a)
                    ))
                });
            }
            (te, ta) => {
                let label = path.label_pending();
                let shown_e = shown(te, &e, label);
                let shown_a = shown(ta, &a, label);
                return Some(path.say(&format!("{shown_e} != {shown_a}")));
            }
        };
        let gap_e = &expected.as_bytes()[e_from..te.start];
        let gap_a = &actual.as_bytes()[a_from..ta.start];
        if gap_e != gap_a {
            return Some(path.say(&format!(
                "spacing {:?} != {:?} before {}",
                show(gap_e),
                show(gap_a),
                te.show()
            )));
        }
        path.step(te);
    }
}

/// How a token appears in the answer: `{` with the label after it (`label`
/// says the token is itself a label), or `<end>`.
fn shown(t: Option<Token<'_>>, rest: &Tokens<'_>, label: bool) -> String {
    match t {
        None => "<end>".into(),
        Some(t) if label => format!("{{{}", t.show()),
        Some(t) if t.is("{") => match rest.peek() {
            Some(l) => format!("{{{}", l.show()),
            None => "{".into(),
        },
        Some(t) => t.show(),
    }
}

/// One level of the path. Names are slices of the expected text, so
/// following a token allocates nothing (a text can be a million levels
/// deep).
enum Step<'a> {
    /// Inside `{...}`: the label once read, and the field whose value is
    /// being read, without its `:`.
    Node {
        label: Option<&'a [u8]>,
        field: Option<&'a [u8]>,
    },
    /// Inside `(...)`: element `index` is next.
    List { index: usize },
}

#[derive(Default)]
struct Path<'a>(Vec<Step<'a>>);

impl<'a> Path<'a> {
    /// The next token is a node's label.
    fn label_pending(&self) -> bool {
        matches!(self.0.last(), Some(Step::Node { label: None, .. }))
    }

    /// Follow one token that both texts have.
    fn step(&mut self, t: Token<'a>) {
        if let Some(Step::Node {
            label: label @ None,
            ..
        }) = self.0.last_mut()
        {
            *label = Some(t.bytes);
            return;
        }
        if t.is("{") {
            self.0.push(Step::Node {
                label: None,
                field: None,
            });
        } else if t.is("(") {
            self.0.push(Step::List { index: 0 });
        } else if t.is("}") || t.is(")") {
            self.0.pop();
            self.value_done();
        } else if let Some(Step::Node {
            field: field @ None,
            ..
        }) = self.0.last_mut()
        {
            // A field name, or a keyword such as A_CONST's NULL or
            // A_EXPR's IN, which belong to no field.
            if let Some(name) = t.bytes.strip_prefix(b":") {
                *field = Some(name);
            }
        } else {
            self.value_done();
        }
    }

    /// A value has been read completely: the field or element it was is
    /// over.
    fn value_done(&mut self) {
        match self.0.last_mut() {
            Some(Step::Node { field, .. }) => *field = None,
            Some(Step::List { index }) => *index += 1,
            None => {}
        }
    }

    /// `path: what`. A node whose label is the difference is left out of
    /// the path, since the answer shows the labels.
    fn say(&self, what: &str) -> String {
        let mut s = String::new();
        for step in &self.0 {
            match step {
                Step::Node { label: None, .. } => {}
                Step::Node {
                    label: Some(label),
                    field,
                } => {
                    if !s.is_empty() {
                        s.push(' ');
                    }
                    s.push('{');
                    s.push_str(&show(label));
                    if let Some(field) = field {
                        s.push_str(" :");
                        s.push_str(&show(field));
                    }
                }
                Step::List { index } => {
                    let _ = write!(s, "[{index}]");
                }
            }
        }
        if s.is_empty() {
            what.to_owned()
        } else {
            format!("{s}: {what}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::first_difference as diff;

    const SELECT_1: &str = "({RAWSTMT :stmt {SELECTSTMT :distinctClause <> :intoClause <> \
        :targetList ({RESTARGET :name <> :indirection <> :val {A_CONST :val 1 :location 7} \
        :location 7}) :fromClause <>} :stmt_location 0 :stmt_len 0})";

    #[test]
    fn equal_texts_have_no_difference() {
        assert_eq!(diff(SELECT_1, SELECT_1), None);
        assert_eq!(diff("<>", "<>"), None);
        assert_eq!(diff("", ""), None);
    }

    #[test]
    fn the_path_names_labels_fields_and_indexes() {
        let actual = SELECT_1.replace(":val 1 :location 7}", ":val 1 :location 8}");
        assert_eq!(
            diff(SELECT_1, &actual).as_deref(),
            Some(
                "[0] {RAWSTMT :stmt {SELECTSTMT :targetList[0] {RESTARGET :val {A_CONST :location: 7 != 8"
            )
        );
        let actual = SELECT_1.replace(":val 1", ":val 2");
        assert_eq!(
            diff(SELECT_1, &actual).as_deref(),
            Some(
                "[0] {RAWSTMT :stmt {SELECTSTMT :targetList[0] {RESTARGET :val {A_CONST :val: 1 != 2"
            )
        );
        // Once a field's value is over, the path no longer names it.
        let actual = SELECT_1.replace(":stmt_len 0", ":stmt_len 9");
        assert_eq!(
            diff(SELECT_1, &actual).as_deref(),
            Some("[0] {RAWSTMT :stmt_len: 0 != 9")
        );
    }

    #[test]
    fn labels_and_structure() {
        let actual = SELECT_1.replace("{SELECTSTMT", "{INSERTSTMT");
        assert_eq!(
            diff(SELECT_1, &actual).as_deref(),
            Some("[0] {RAWSTMT :stmt: {SELECTSTMT != {INSERTSTMT")
        );
        let actual = SELECT_1.replace(":intoClause <>", ":intoClause ()");
        assert_eq!(
            diff(SELECT_1, &actual).as_deref(),
            Some("[0] {RAWSTMT :stmt {SELECTSTMT :intoClause: <> != (")
        );
        let actual = SELECT_1.replace(":val {A_CONST", ":val <>");
        assert_eq!(
            diff(SELECT_1, &actual).as_deref(),
            Some("[0] {RAWSTMT :stmt {SELECTSTMT :targetList[0] {RESTARGET :val: {A_CONST != <>")
        );
        let actual = SELECT_1.replace(" :intoClause <>", "");
        assert_eq!(
            diff(SELECT_1, &actual).as_deref(),
            Some("[0] {RAWSTMT :stmt {SELECTSTMT: :intoClause != :targetList")
        );
    }

    #[test]
    fn lists_and_ends() {
        assert_eq!(diff("(1 2)", "(1 2 3)").as_deref(), Some("[2]: ) != 3"));
        assert_eq!(diff("(1 2)", "(1 2").as_deref(), Some("[2]: ) != <end>"));
        assert_eq!(
            diff("((1 2) (3 4))", "((1 2) (3 5))").as_deref(),
            Some("[1][1]: 4 != 5")
        );
        assert_eq!(
            diff("({A :x (\"a\" \"b\")})", "({A :x (\"a\" \"c\")})").as_deref(),
            Some("[0] {A :x[1]: \"b\" != \"c\"")
        );
        assert_eq!(
            diff("{A_EXPR IN :name (\"=\")}", "{A_EXPR :name (\"=\")}").as_deref(),
            Some("{A_EXPR: IN != :name")
        );
        assert_eq!(diff("<>", "(1)").as_deref(), Some("<> != ("));
        assert_eq!(diff("", "<>").as_deref(), Some("<end> != <>"));
    }

    #[test]
    fn spacing() {
        assert_eq!(
            diff("(1 2)", "(1  2)").as_deref(),
            Some("[1]: spacing \" \" != \"  \" before 2")
        );
        assert_eq!(
            diff("(1)", "(1) ").as_deref(),
            Some("after the last token: \"\" != \" \"")
        );
        assert_eq!(
            diff("(1)", " (1)").as_deref(),
            Some("spacing \"\" != \" \" before (")
        );
    }

    #[test]
    fn long_tokens_are_shortened() {
        let long = "x".repeat(200);
        let d = diff(&format!("(\"{long}\")"), "(\"y\")").unwrap();
        assert!(d.starts_with("[0]: \"xxx"), "{d}");
        assert!(d.contains("...") && d.ends_with("!= \"y\""), "{d}");
        assert!(d.len() < 100, "{d}");
    }
}
