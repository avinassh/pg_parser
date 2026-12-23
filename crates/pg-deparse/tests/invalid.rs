//! Trees that no parse makes, made by hand from one that a parse does:
//! the printer refuses each as invalid (decision D101). Printed, each
//! would read back as another tree, or, where the printer writes the
//! node's text as it is, as more tokens than the node holds.

use pg_ast::walk::preorder;
use pg_ast::{
    AConst, AStar, Ast, BitString, CmdType, CurrentOfExpr, Float, InsertStmt, ListId, ListRef,
    MergeMatchKind, MergeStmt, MergeWhenClause, MultiAssignRef, NodeId, NodeKind, OnConflictAction,
    OnConflictClause, OverridingKind, PgString, RangeVar, ResTarget, Value,
};
use pg_deparse::{ErrorKind, deparse};
use pg_parser::{ParseOptions, ParseOutput, RawParseMode, parse};

fn parsed(sql: &str) -> ParseOutput {
    match parse(sql, &ParseOptions::default()) {
        Ok(out) => out,
        Err(e) => panic!("{sql:?} does not parse: {e:?}"),
    }
}

/// The first node of the statements, in pre-order, that `pick` takes.
fn find(out: &ParseOutput, mut pick: impl FnMut(&Ast, NodeId) -> bool) -> NodeId {
    let mut found = None;
    for root in ListRef::new(&out.ast, out.stmts).ids().iter().flatten() {
        preorder(&out.ast, *root, &mut |id| {
            if found.is_none() && pick(&out.ast, id) {
                found = Some(id);
            }
        });
    }
    found.expect("no node to edit")
}

/// The `n`th node of type `T` of the statements, in pre-order, from 0.
fn nth<T: NodeKind>(out: &ParseOutput, n: usize) -> NodeId {
    let mut seen = 0;
    find(out, |ast, id| {
        let hit = ast.cast::<T>(id).is_some() && seen == n;
        seen += usize::from(ast.cast::<T>(id).is_some());
        hit
    })
}

/// `sql` with its `n`th node of type `T` changed by `change`.
fn with_nth<T: NodeKind>(sql: &str, n: usize, change: impl FnOnce(&mut T)) -> ParseOutput {
    let mut out = parsed(sql);
    let id = nth::<T>(&out, n);
    let node = out.ast.cast::<T>(id).expect("the node");
    change(out.ast.get_mut(node));
    out
}

/// The `String` node whose text is `text`.
fn string_node(out: &ParseOutput, text: &str) -> NodeId {
    find(out, |ast, id| {
        ast.cast::<PgString>(id)
            .is_some_and(|s| ast.strs().get(ast.get(s).sval) == text)
    })
}

/// The first `A_Const`.
fn a_const(out: &ParseOutput) -> NodeId {
    find(out, |ast, id| ast.cast::<AConst>(id).is_some())
}

fn printed(out: &ParseOutput) -> Result<String, pg_deparse::DeparseError> {
    deparse(&out.ast, out.stmts, RawParseMode::Default)
}

fn refused(out: &ParseOutput, what: &str) {
    match printed(out) {
        Err(e) => assert_eq!(e.kind, ErrorKind::Invalid, "{what}: {e}"),
        Ok(text) => panic!("{what} printed as {text:?}"),
    }
}

/// `sql` with the text of its `String` node `old` replaced by `new`.
fn with_string(sql: &str, old: &str, new: &str) -> ParseOutput {
    let mut out = parsed(sql);
    let id = string_node(&out, old);
    let text = out.ast.strs_mut().push(new).expect("room for the text");
    let s = out.ast.cast::<PgString>(id).expect("a String");
    out.ast.get_mut(s).sval = text;
    out
}

/// `sql` with the value of its first `A_Const` replaced by what `value`
/// makes of `text`.
fn with_const(sql: &str, text: &str, value: impl Fn(pg_ast::StrId) -> Value) -> ParseOutput {
    let mut out = parsed(sql);
    let id = a_const(&out);
    let text = out.ast.strs_mut().push(text).expect("room for the text");
    let c = out.ast.cast::<AConst>(id).expect("an A_Const");
    out.ast.get_mut(c).val = Some(value(text));
    out
}

#[test]
fn operator_names_must_be_one_operator() {
    for op in ["+ 1) OR (1", "!=", "=>", "=-", "@--", ""] {
        refused(&with_string("SELECT a + b", "+", op), op);
    }
    // A qualified operator's last name too.
    refused(
        &with_string(
            "SELECT a OPERATOR(s.+) b",
            "+",
            "+ b; DROP TABLE t; SELECT a +",
        ),
        "a qualified operator",
    );
    let out = with_string("SELECT a + b", "+", "@@");
    assert_eq!(printed(&out).expect("prints"), "SELECT a @@ b");
}

#[test]
fn floats_must_be_numbers_the_scanner_keeps_as_text() {
    let float = |fval| Value::Float(Float { fval });
    for f in ["1 OR 1 = 1", "5", "-5", "1e", "", "1.5; SELECT 2"] {
        refused(&with_const("SELECT 1.5", f, float), f);
    }
    let out = with_const("SELECT 1.5", "2147483648", float);
    assert_eq!(printed(&out).expect("prints"), "SELECT 2147483648");
}

#[test]
fn bit_strings_and_strings_must_read_back_whole() {
    let bits = |bsval| Value::BitString(BitString { bsval });
    refused(&with_const("SELECT B'1'", "b1' OR '1", bits), "a quote");
    refused(&with_const("SELECT B'1'", "1", bits), "no b or x");
    let string = |sval| Value::String(PgString { sval });
    refused(&with_const("SELECT 'a'", "a\0b", string), "a NUL");
    let out = with_const("SELECT 'a'", "it's", string);
    assert_eq!(printed(&out).expect("prints"), "SELECT 'it''s'");
}

#[test]
fn names_must_survive_the_scanner() {
    // The scanner cuts a name to 63 bytes.
    let long = "n".repeat(64);
    refused(&with_string("SELECT abc", "abc", &long), "64 bytes");
    refused(&with_string("SELECT abc", "abc", "a\0b"), "a NUL");
    refused(&with_string("SELECT abc", "abc", ""), "empty");
    let fits = "n".repeat(63);
    let out = with_string("SELECT abc", "abc", &fits);
    assert_eq!(printed(&out).expect("prints"), format!("SELECT {fits}"));
}

#[test]
fn dml_tables_must_be_what_gram_y_builds() {
    // INSERT's table is a `qualified_name`, which takes no ONLY.
    let only = with_nth::<RangeVar>("INSERT INTO t VALUES (1)", 0, |r| r.inh = false);
    refused(&only, "INSERT INTO ONLY");
    // A persistence comes from CREATE's TEMP and UNLOGGED alone.
    let temp = with_nth::<RangeVar>("UPDATE t SET a = 1", 0, |r| r.relpersistence = b't');
    refused(&temp, "a temporary table in UPDATE");
    // Parse analysis fills in a cursor's parameter, which gram.y leaves 0.
    let param = with_nth::<CurrentOfExpr>("DELETE FROM t WHERE CURRENT OF c", 0, |c| {
        c.cursor_param = 1;
    });
    refused(&param, "a cursor's parameter");
}

#[test]
fn insert_columns_must_be_what_gram_y_builds() {
    // `DEFAULT VALUES` takes no columns.
    let no_query = with_nth::<InsertStmt>("INSERT INTO t (a) SELECT 1", 0, |i| {
        i.select_stmt = None;
    });
    refused(&no_query, "DEFAULT VALUES with columns");
    // A column has a name and indirection, and no value.
    let mut valued = parsed("INSERT INTO t (a) VALUES (1)");
    let value = a_const(&valued);
    let column = nth::<ResTarget>(&valued, 0);
    let column = valued.ast.cast::<ResTarget>(column).expect("a ResTarget");
    valued.ast.get_mut(column).val = Some(value);
    refused(&valued, "an INSERT column with a value");
    // `check_indirection` takes `.*` only at the end, so `a.*.c` would not
    // read back.
    let mut star = parsed("INSERT INTO t (a.b.c) VALUES (1)");
    let column = nth::<ResTarget>(&star, 0);
    let column = star.ast.cast::<ResTarget>(column).expect("a ResTarget");
    let indirection = star.ast.get(column).indirection;
    let a_star = NodeId::from(star.ast.alloc(AStar {}));
    star.ast.lists_mut().items_mut(indirection)[0] = Some(a_star);
    refused(&star, "a * before the end of the indirection");
}

#[test]
fn set_groups_must_be_whole() {
    let sql = "UPDATE t SET (a, b) = (1, 2), c = 3";
    // The second column of the group numbered 1, as if it began another.
    refused(
        &with_nth::<MultiAssignRef>(sql, 1, |m| m.colno = 1),
        "a group numbered twice from 1",
    );
    // A group of three columns that has two.
    let short = with_nth::<MultiAssignRef>(sql, 0, |m| m.ncolumns = 3);
    let short = {
        let mut out = short;
        let second = nth::<MultiAssignRef>(&out, 1);
        let second = out
            .ast
            .cast::<MultiAssignRef>(second)
            .expect("a MultiAssignRef");
        out.ast.get_mut(second).ncolumns = 3;
        out
    };
    refused(&short, "a group that ends early");
    // The group's columns with two values: the second takes `c`'s.
    let mut two = parsed(sql);
    let three = nth::<AConst>(&two, 2);
    let second = nth::<MultiAssignRef>(&two, 1);
    let second = two
        .ast
        .cast::<MultiAssignRef>(second)
        .expect("a MultiAssignRef");
    two.ast.get_mut(second).source = Some(three);
    refused(&two, "a group with two values");
    // A copy of the value, as a tree read back from node text has, is the
    // same value.
    let mut copy = parsed(sql);
    let second = nth::<MultiAssignRef>(&copy, 1);
    let second = copy
        .ast
        .cast::<MultiAssignRef>(second)
        .expect("a MultiAssignRef");
    let source = copy.ast.get(second).source.expect("a value");
    let copied = copy.ast.copy_subtree(source).expect("room for the copy");
    copy.ast.get_mut(second).source = Some(copied);
    assert_eq!(
        printed(&copy).expect("prints"),
        "UPDATE t SET (a, b) = (1, 2), c = 3"
    );
}

#[test]
fn on_conflict_actions_must_be_what_gram_y_builds() {
    let sql = "INSERT INTO t VALUES (1) ON CONFLICT DO NOTHING";
    // `DO NOTHING` takes no WHERE.
    let mut filtered = parsed(sql);
    let value = a_const(&filtered);
    let clause = nth::<OnConflictClause>(&filtered, 0);
    let clause = filtered
        .ast
        .cast::<OnConflictClause>(clause)
        .expect("an OnConflictClause");
    filtered.ast.get_mut(clause).where_clause = Some(value);
    refused(&filtered, "DO NOTHING with WHERE");
    // `ONCONFLICT_NONE` means no clause at all; gram.y never puts it in
    // one.
    let none = with_nth::<OnConflictClause>(sql, 0, |c| {
        c.action = OnConflictAction::OnconflictNone;
    });
    refused(&none, "ON CONFLICT without an action");
}

#[test]
fn merge_actions_must_suit_their_when_clause() {
    let sql = "MERGE INTO t USING s ON true \
        WHEN MATCHED THEN DELETE \
        WHEN NOT MATCHED THEN INSERT VALUES (1) \
        WHEN NOT MATCHED THEN INSERT DEFAULT VALUES";
    // WHEN MATCHED takes UPDATE, DELETE and DO NOTHING; WHEN NOT MATCHED
    // takes INSERT and DO NOTHING.
    let matched_insert = with_nth::<MergeWhenClause>(sql, 1, |w| {
        w.match_kind = MergeMatchKind::MergeWhenMatched;
    });
    refused(&matched_insert, "WHEN MATCHED THEN INSERT");
    let unmatched_delete = with_nth::<MergeWhenClause>(sql, 0, |w| {
        w.match_kind = MergeMatchKind::MergeWhenNotMatchedByTarget;
    });
    refused(&unmatched_delete, "WHEN NOT MATCHED THEN DELETE");
    // VALUES belong to INSERT.
    let delete_values = with_nth::<MergeWhenClause>(sql, 1, |w| {
        w.match_kind = MergeMatchKind::MergeWhenMatched;
        w.command_type = CmdType::CmdDelete;
    });
    refused(&delete_values, "DELETE with VALUES");
    // SELECT is no action.
    let select = with_nth::<MergeWhenClause>(sql, 0, |w| w.command_type = CmdType::CmdSelect);
    refused(&select, "THEN SELECT");
    // DEFAULT VALUES takes no OVERRIDING.
    let overriding = with_nth::<MergeWhenClause>(sql, 2, |w| {
        w.r#override = OverridingKind::OverridingUserValue;
    });
    refused(&overriding, "DEFAULT VALUES with OVERRIDING");
    // `merge_when_list` has one clause at least.
    let no_when = with_nth::<MergeStmt>(sql, 0, |m| m.merge_when_clauses = ListId::NIL);
    refused(&no_when, "MERGE without a WHEN clause");
}

/// PostgreSQL 19's lock strength belongs to `DO SELECT` alone (gram.y
/// L12579-L12616 at REL_19_0).
#[cfg(not(feature = "pg18"))]
#[test]
fn a_lock_strength_belongs_to_do_select() {
    let sql = "INSERT INTO t VALUES (1) ON CONFLICT (a) DO UPDATE SET a = 1";
    let locked = with_nth::<OnConflictClause>(sql, 0, |c| {
        c.lock_strength = pg_ast::LockClauseStrength::LcsForupdate;
    });
    refused(&locked, "DO UPDATE with a lock strength");
}
