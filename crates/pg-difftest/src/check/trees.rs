//! Our tree code on every tree that our parser accepts (TODO.md item 27,
//! decision D112).
//!
//! L2 compares our node text with PostgreSQL's, so it checks the parser
//! and the writer. The rest of pg-ast's tree code, which turso runs on
//! every tree, is checked here, against that node text:
//!
//! | What | Holds when |
//! |---|---|
//! | `equal`, `equal_exact` | a copy of the statement list made with [`Ast::copy_subtree`], as `copyObject` copies `raw_parser`'s list, is [`walk::equal`] and [`walk::equal_exact`] to it |
//! | `copy text` | the copy's node text is the original's, byte for byte |
//! | `count <type>` | [`walk::preorder`] and [`NodeRef::descendants`] over each statement visit as many nodes of each type as [`pg_node_text::read_list`] builds when it reads the node text back into a new [`Ast`]: that `Ast`'s nodes, counted by [`Ast::len`] and [`Ast::tag`], without a walker |
//! | `depth` | [`walk::depth`] of each statement, of which `ParseOutput::max_depth` takes the largest and which turso asks for on every parse (decision D78), is that of the statement the reader builds, which shares no node |
//! | `read` | the reader reads the node text |
//!
//! The walkers and the reader treat lists the same way, so the counts
//! match as they are. A `List *` field is no node for either. A list where
//! C has a `Node *`, in a field or as a list element, is a `List` node for
//! both: the parser stores one (`Ast::list_node`), the walkers visit it,
//! the writer writes its elements in brackets, and the reader makes one
//! for the brackets. NIL there is NULL for all of them. The writer writes
//! a list without elements as `<>`, which the reader reads as NIL, so a
//! `List` node with no elements would count once for the walkers and
//! never for the reader; `pg_ast::ListPool` makes no such list ("Only NIL
//! is empty"), and if the parser ever did, the counts would show it. A
//! node that gram.y shares between two parents is visited twice and
//! written twice, and the reader builds it twice: it counts twice
//! everywhere. The value inside an `A_Const` is no node for any of them.
//!
//! So the copy, `preorder`, `descendants`, the node text and the reader
//! all follow every path to a shared node, as `copyObject` and
//! `nodeToString` do, and on nested multi-column SETs (`SET (a, b) =
//! (WITH w AS (UPDATE t SET (a, b) = ...) ...)`) they take time and
//! memory that grow with the paths, not with the input. The checks take
//! about four times what writing the node text takes, which L2 writes
//! anyway whenever the oracle prints its tree, as large: at 17 levels of
//! two columns, 1,029 bytes, the node text is 257 MB and takes 0.5 s to
//! write in a release build, and the checks 2.2 s, with a copy of 3.0
//! million nodes and as many read back.
//!
//! A [`Problem`] says what failed, the same on every input where it fails
//! (`what`), and with this input's numbers (`detail`). `check` reports
//! the problems of a statement as a failure of their own, `trees`, as it
//! reports a panic, and `reduce` keeps a finding by their `what`. A panic
//! in this code is a problem too, `panic at <file>:<line>:<column>`
//! ([`super::ours`]). The `parse` fuzz target asserts that a parse has
//! none.

use std::fmt;

use pg_ast::view::NodeRef;
use pg_ast::{Ast, List, ListId, NodeId, NodeTag, walk};

/// What our tree code got wrong on one tree (module docs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// What failed, the same on every input where it fails: `equal`,
    /// `equal_exact`, `copy text`, `count <type>`, `read` or `panic at
    /// <place>`.
    pub what: String,
    /// What failed, with this input's numbers.
    pub detail: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.what, self.detail)
    }
}

/// Run the checks of the module docs on the statement list `stmts` of
/// `ast`, whose node text is `text`, and return what fails. The copy's
/// nodes and lists stay at the end of `ast`, where nothing reaches them.
pub fn check(ast: &mut Ast, stmts: ListId, text: &str) -> Vec<Problem> {
    let mut problems = Vec::new();
    counts(ast, stmts, text, &mut problems);
    copy(ast, stmts, text, &mut problems);
    problems
}

/// `count <type>`, `depth` and `read`.
fn counts(ast: &Ast, stmts: ListId, text: &str, problems: &mut Vec<Problem>) {
    let types = NodeTag::ALL.len();
    let mut preorder = vec![0usize; types];
    let mut descendants = vec![0usize; types];
    for &stmt in ast.lists().items(stmts).iter().flatten() {
        walk::preorder(ast, stmt, &mut |id| preorder[ast.tag(id) as usize] += 1);
        // An id that names no node counts nothing, and differs.
        for node in NodeRef::new(ast, stmt)
            .into_iter()
            .flat_map(NodeRef::descendants)
        {
            descendants[node.tag() as usize] += 1;
        }
    }
    let mut read = Ast::new("");
    let read_stmts = match pg_node_text::read_list(&mut read, text) {
        Ok(list) => list,
        Err(e) => {
            problems.push(Problem {
                what: "read".into(),
                detail: format!("pg_node_text::read_list refuses our node text: {e}"),
            });
            return;
        }
    };
    depths(ast, stmts, &read, read_stmts, problems);
    let mut written = vec![0usize; types];
    for i in 0..read.len() {
        written[read.tag(NodeId::from_index(i)) as usize] += 1;
    }
    for (tag, ((&p, &d), &w)) in NodeTag::ALL
        .iter()
        .zip(preorder.iter().zip(&descendants).zip(&written))
    {
        if p != w || d != w {
            problems.push(Problem {
                what: format!("count {}", tag.meta().c_name),
                detail: format!(
                    "walk::preorder visits {p}, NodeRef::descendants {d}, and the node text \
                     holds {w}"
                ),
            });
        }
    }
}

/// `depth`: [`walk::depth`] of each statement of `stmts` in `ast`, and of
/// the one in the same place of `read_stmts`, which the reader built in
/// `read` from the node text. Where the parser shares a node, the reader's
/// tree has a copy of it for each path, so this compares the depth of a
/// tree that shares with that of one that does not.
fn depths(ast: &Ast, stmts: ListId, read: &Ast, read_stmts: ListId, problems: &mut Vec<Problem>) {
    let depth = |ast: &Ast, stmt: &Option<NodeId>| stmt.map_or(0, |id| walk::depth(ast, id));
    let ours = ast.lists().items(stmts);
    let theirs = read.lists().items(read_stmts);
    // A statement more or less is a `count RawStmt` too.
    let differs = ours
        .iter()
        .zip(theirs)
        .enumerate()
        .map(|(i, (o, t))| (i, depth(ast, o), depth(read, t)))
        .find(|(_, o, t)| o != t);
    if let Some((i, o, t)) = differs {
        problems.push(Problem {
            what: "depth".into(),
            detail: format!(
                "walk::depth of statement {i} is {o}, and {t} for the one the node text holds"
            ),
        });
    }
}

/// `equal`, `equal_exact` and `copy text`.
fn copy(ast: &mut Ast, stmts: ListId, text: &str, problems: &mut Vec<Problem>) {
    // `copyObject` of `raw_parser`'s list: the list as a node. NIL, no
    // statement, has nothing to copy.
    let Some(original) = ast.list_node(stmts) else {
        return;
    };
    // Where a list is too long to copy, `copyObject` fails too (decision
    // D79); only inputs of 134 MB and more have such a list.
    let Ok(copy) = ast.copy_subtree(original) else {
        return;
    };
    compare_copy(ast, original, copy, text, problems);
}

/// The checks of a copy `copy` of `original`, whose node text is `text`.
fn compare_copy(
    ast: &Ast,
    original: NodeId,
    copy: NodeId,
    text: &str,
    problems: &mut Vec<Problem>,
) {
    for (what, equal) in [
        (
            "equal",
            walk::equal as fn(&Ast, NodeId, &Ast, NodeId) -> bool,
        ),
        ("equal_exact", walk::equal_exact),
    ] {
        if !equal(ast, original, ast, copy) {
            problems.push(Problem {
                what: what.into(),
                detail: format!("the copy of the statement list is not walk::{what} to it"),
            });
        }
    }
    let Some(list) = ast.try_get::<List>(copy) else {
        problems.push(Problem {
            what: "copy text".into(),
            detail: format!("the copy of a List node is a {:?}", ast.tag(copy)),
        });
        return;
    };
    let copied = pg_node_text::list_to_string(ast, list.items);
    if copied != text {
        let at = pg_node_text::first_difference(text, &copied);
        problems.push(Problem {
            what: "copy text".into(),
            detail: format!(
                "the copy's node text differs from the original's at {}",
                at.as_deref().unwrap_or("(no token differs)")
            ),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pg_ast::{ColumnRef, Loc};
    use pg_parser::{ParseOptions, parse};

    fn checked(sql: &str) -> Vec<Problem> {
        let mut out = parse(sql, &ParseOptions::default()).expect("parses");
        let text = pg_node_text::list_to_string(&out.ast, out.stmts);
        check(&mut out.ast, out.stmts, &text)
    }

    /// The checks hold on trees with every kind of child: lists in
    /// `List *` fields and as `Node *`, NULL elements (`SELECT
    /// DISTINCT`), an `A_Const`, and a subtree that gram.y shares between
    /// two parents (`(a, b) = ...`, two `MultiAssignRef`s).
    #[test]
    fn the_checks_hold_on_parsed_trees() {
        for sql in [
            "",
            ";",
            "SELECT DISTINCT t.a + 1, 'x' FROM s.t WHERE a IN (1, 2)",
            "UPDATE t SET (a, b) = (SELECT 1, 2)",
            "CREATE TABLE t (a int DEFAULT 1, b text[]) WITH (fillfactor = 70); \
             VALUES (1, 2), (3, 4)",
        ] {
            assert_eq!(checked(sql), Vec::new(), "{sql:?}");
        }
    }

    /// gram.y gives each column of `SET (c0, c1, c2) = (...)` the same
    /// source (`set_clause`, gram.y L12526-L12546), so SETs nested six
    /// deep reach their innermost SELECT along 3^6 paths. The copy, the
    /// walks and the reader each follow every one of them, as
    /// `copyObject` does, and still agree with the node text.
    #[test]
    fn the_checks_hold_on_nested_shared_subtrees() {
        let mut query = "SELECT 1, 1, 1".to_owned();
        for _ in 1..6 {
            query = format!(
                "WITH w AS (UPDATE t SET (c0, c1, c2) = ({query}) RETURNING 1) SELECT 1, 1, 1"
            );
        }
        let sql = format!("UPDATE t SET (c0, c1, c2) = ({query})");
        let mut out = parse(&sql, &ParseOptions::default()).expect("parses");
        let text = pg_node_text::list_to_string(&out.ast, out.stmts);
        let mut read = Ast::new("");
        pg_node_text::read_list(&mut read, &text).expect("reads");
        // The reader's tree has a node for each path.
        assert!(read.len() > 3usize.pow(6), "{} nodes", read.len());
        assert!(read.len() > 10 * out.ast.len(), "{} nodes", out.ast.len());
        assert_eq!(check(&mut out.ast, out.stmts, &text), Vec::new());
    }

    /// A statement that the node text holds deeper than the tree is, as
    /// a `walk::depth` that misses a level would give, is a problem.
    #[test]
    fn a_depth_that_differs_is_a_problem() {
        let out = parse("SELECT a.b", &ParseOptions::default()).expect("parses");
        let text = pg_node_text::list_to_string(&out.ast, out.stmts);
        let mut read = Ast::new("");
        let read_stmts = pg_node_text::read_list(&mut read, &text).expect("reads");
        let mut problems = Vec::new();
        depths(&out.ast, out.stmts, &read, read_stmts, &mut problems);
        assert_eq!(problems, Vec::new());
        // The tree of `SELECT 1` against that text: its `A_Const` is two
        // levels less than the `ColumnRef`, its `fields` and its `String`.
        let shallow = parse("SELECT 1", &ParseOptions::default()).expect("parses");
        depths(
            &shallow.ast,
            shallow.stmts,
            &read,
            read_stmts,
            &mut problems,
        );
        assert_eq!(
            problems,
            [Problem {
                what: "depth".into(),
                detail: "walk::depth of statement 0 is 5, and 7 for the one the node text holds"
                    .into(),
            }]
        );
    }

    /// A node text with a node that the tree does not have, as a writer
    /// that writes a node twice, or walkers that skip one, would give;
    /// and a node text that does not read.
    #[test]
    fn a_count_that_differs_is_a_problem() {
        let mut out = parse("SELECT a", &ParseOptions::default()).expect("parses");
        let text = pg_node_text::list_to_string(&out.ast, out.stmts);
        // The node text with one more String than the tree has.
        let more = text.replacen(":fields (\"a\")", ":fields (\"a\" \"b\")", 1);
        assert_ne!(more, text);
        let problems = check(&mut out.ast, out.stmts, &more);
        let whats: Vec<&str> = problems.iter().map(|p| p.what.as_str()).collect();
        assert_eq!(whats, ["count String", "copy text"], "{problems:?}");
        assert_eq!(
            problems[0].detail,
            "walk::preorder visits 1, NodeRef::descendants 1, and the node text holds 2"
        );
        assert!(
            problems[1]
                .detail
                .starts_with("the copy's node text differs"),
            "{problems:?}"
        );
        // A text that does not read.
        let problems = check(&mut out.ast, out.stmts, "({RAWSTMT");
        assert_eq!(problems[0].what, "read", "{problems:?}");
    }

    /// A copy that is not equal to its original, as a bug in
    /// `copy_subtree` would make: a location changed, which only
    /// `equal_exact` and the node text see, then a list taken away, which
    /// `equal` sees too.
    #[test]
    fn a_copy_that_differs_is_a_problem() {
        let mut out = parse("SELECT a", &ParseOptions::default()).expect("parses");
        let text = pg_node_text::list_to_string(&out.ast, out.stmts);
        let original = out.ast.list_node(out.stmts).expect("a statement");
        let before = out.ast.len();
        let copy = out.ast.copy_subtree(original).expect("copies");
        let whats = |ast: &Ast| {
            let mut problems = Vec::new();
            compare_copy(ast, original, copy, &text, &mut problems);
            problems.into_iter().map(|p| p.what).collect::<Vec<_>>()
        };
        assert_eq!(whats(&out.ast), Vec::<String>::new());
        let column = (before..out.ast.len())
            .map(NodeId::from_index)
            .find_map(|id| out.ast.cast::<ColumnRef>(id))
            .expect("the copy's ColumnRef");
        out.ast.get_mut(column).location = Loc(99);
        assert_eq!(whats(&out.ast), ["equal_exact", "copy text"]);
        out.ast.get_mut(column).fields = ListId::NIL;
        assert_eq!(whats(&out.ast), ["equal", "equal_exact", "copy text"]);
    }
}
