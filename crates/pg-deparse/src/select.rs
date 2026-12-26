//! SELECT (`SelectStmt`, gram.y L12823-L14130) and its parts: the items
//! of FROM, joins, common table expressions, windows, sorting, limits and
//! locking, and PL/pgSQL's expressions and assignments, which are SELECTs
//! without the keyword.
//!
//! gram.y attaches ORDER BY, LIMIT, FOR UPDATE and WITH to the
//! `SelectStmt` they follow (`insertSelectOptions`, gram.y L19026-L19103),
//! and parentheses around a SELECT add no node. So a SELECT prints as its
//! WITH, its body and those clauses, and goes in parentheses where gram.y
//! takes `select_with_parens`, and where it is an operand of a set
//! operation that the clauses or the operators' precedence would split
//! (gram.y L825-L826). In a SELECT with both WITH TIES and SKIP LOCKED,
//! parentheses hold all that is after its WITH clause and before its
//! locking clauses.

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::{
    Alias, CommonTableExpr, CteMaterialize, GroupingSetKind, JoinExpr, JoinType, LimitOption,
    LockClauseStrength, LockWaitPolicy, NodeTag, OnCommitAction, RangeVar, SelectStmt,
    SetOperation, SortByDir, SortByNulls, WithClause,
};

use crate::DeparseError;
use crate::expr::{self, aexpr_const, any_op, check_indirection, func_name, is_star, window_spec};
use crate::machine::{Printer, R, Role, Sel, Sep, invalid, never_set};
use crate::out::{Class, Punct};
use crate::parts;
use crate::prec::Ex;

// `RangeVar.relpersistence` (pg_class.h L178-L180).
pub(crate) use pg_parser::actions::support::{
    RELPERSISTENCE_PERMANENT as PERMANENT, RELPERSISTENCE_TEMP as TEMP,
    RELPERSISTENCE_UNLOGGED as UNLOGGED,
};

/// The level of a set operation (gram.y L825-L826): UNION and EXCEPT bind
/// less tightly than INTERSECT, and all three are `%left`. A SELECT that
/// is no set operation never splits.
fn set_level(op: SetOperation) -> u8 {
    match op {
        SetOperation::SetopUnion | SetOperation::SetopExcept => 1,
        SetOperation::SetopIntersect => 2,
        SetOperation::SetopNone => u8::MAX,
    }
}

/// Whether `s` has a clause that `insertSelectOptions` attaches.
fn has_options(s: View<'_, SelectStmt>) -> bool {
    !s.sort_clause().is_empty()
        || s.limit_offset().is_some()
        || s.limit_count().is_some()
        || !s.locking_clause().is_empty()
        || s.with_clause().is_some()
}

/// Prints a `SelectStmt`.
pub(crate) fn select_stmt<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, how: Sel) -> R {
    let NodeRef::SelectStmt(s) = node else {
        return Err(invalid(Some(node.tag()), "a query that is not a SELECT"));
    };
    match how {
        Sel::Plain => plain(p, s),
        Sel::Parens => {
            p.p(Punct::Open);
            plain(p, s)?;
            p.p(Punct::Close);
            Ok(())
        }
        Sel::Arm { level, right } => {
            let own = set_level(s.op());
            if has_options(s) || own < level || (right && own <= level) {
                p.p(Punct::Open);
                plain(p, s)?;
                p.p(Punct::Close);
                Ok(())
            } else {
                plain(p, s)
            }
        }
        Sel::Plpgsql => plpgsql(p, s),
    }
}

/// `select_no_parens` (gram.y L12843-L12900): WITH, the body, then ORDER
/// BY, LIMIT and FOR UPDATE.
fn plain<'a>(p: &mut Printer<'a>, s: View<'a, SelectStmt>) -> R {
    if let Some(w) = s.with_clause() {
        with_clause(p, w)?;
    }
    // gram.y refuses SKIP LOCKED in the query that has WITH TIES, and
    // takes it after that query's parentheses (`insertSelectOptions`,
    // gram.y L19067-L19093), which add no node. The WITH clause stays
    // before them: inside, its queries would take more of Bison's stack.
    let apart = s.limit_option() == LimitOption::WithTies
        && s.locking_clause().iter().any(|l| {
            matches!(l, Some(NodeRef::LockingClause(l))
                if l.wait_policy() == LockWaitPolicy::LockWaitSkip)
        });
    if apart {
        p.p(Punct::Open);
    }
    match s.op() {
        SetOperation::SetopNone => {
            if s.larg().is_some() || s.rarg().is_some() || s.all() {
                return Err(invalid(
                    Some(NodeTag::SelectStmt),
                    "operands without a set operation",
                ));
            }
            if s.values_lists().is_empty() {
                p.kw("SELECT");
                simple(p, s, true)?;
            } else {
                values(p, s)?;
            }
        }
        op => {
            if !s.distinct_clause().is_empty()
                || s.into_clause().is_some()
                || !s.target_list().is_empty()
                || !s.from_clause().is_empty()
                || s.where_clause().is_some()
                || !s.group_clause().is_empty()
                || s.group_distinct()
                || s.having_clause().is_some()
                || !s.window_clause().is_empty()
                || !s.values_lists().is_empty()
            {
                return Err(invalid(
                    Some(NodeTag::SelectStmt),
                    "a set operation with clauses of a simple SELECT",
                ));
            }
            let (Some(larg), Some(rarg)) = (s.larg(), s.rarg()) else {
                return Err(invalid(
                    Some(NodeTag::SelectStmt),
                    "a set operation without both operands",
                ));
            };
            let level = set_level(op);
            p.node(
                NodeRef::SelectStmt(larg),
                Role::Select(Sel::Arm {
                    level,
                    right: false,
                }),
            );
            p.kw(match op {
                SetOperation::SetopUnion => "UNION",
                SetOperation::SetopIntersect => "INTERSECT",
                _ => "EXCEPT",
            });
            if s.all() {
                p.kw("ALL");
            }
            p.node(
                NodeRef::SelectStmt(rarg),
                Role::Select(Sel::Arm { level, right: true }),
            );
        }
    }
    options(p, s)?;
    if apart {
        p.p(Punct::Close);
    }
    p.list(s.locking_clause(), Sep::Nothing, Role::Lock);
    Ok(())
}

/// `with_clause` (gram.y L13011-L13033): `WITH [RECURSIVE]` and the
/// queries, which SELECT, INSERT, UPDATE, DELETE and MERGE take.
pub(crate) fn with_clause<'a>(p: &mut Printer<'a>, w: View<'a, WithClause>) -> R {
    p.kw(if w.recursive() {
        "WITH RECURSIVE"
    } else {
        "WITH"
    });
    if w.ctes().is_empty() {
        return Err(invalid(Some(NodeTag::WithClause), "WITH without queries"));
    }
    p.list(w.ctes(), Sep::Comma, Role::Cte);
    Ok(())
}

/// `simple_select`'s clauses after `SELECT` (gram.y L12935-L13001), or,
/// when `select` is false, `PLpgSQL_Expr`'s (gram.y L17560-L17591), which
/// has no INTO, and takes DISTINCT without a target.
fn simple<'a>(p: &mut Printer<'a>, s: View<'a, SelectStmt>, select: bool) -> R {
    let tag = NodeTag::SelectStmt;
    let distinct = s.distinct_clause();
    if !distinct.is_empty() {
        if select && s.target_list().is_empty() {
            return Err(invalid(Some(tag), "SELECT DISTINCT without a target"));
        }
        // `DISTINCT` is `list_make1(NIL)` (gram.y L13211-L13214).
        if distinct.ids() == [None] {
            p.kw("DISTINCT");
        } else {
            p.kw("DISTINCT ON");
            p.p(Punct::Open);
            p.list(distinct, Sep::Comma, Role::Expr(Ex::TOP));
            p.p(Punct::Close);
        }
    }
    p.list(s.target_list(), Sep::Comma, Role::Target);
    if let Some(i) = s.into_clause() {
        if !select {
            return Err(invalid(Some(tag), "INTO where gram.y takes none"));
        }
        into_clause(p, i)?;
    }
    if !s.from_clause().is_empty() {
        p.kw("FROM");
        p.list(s.from_clause(), Sep::Comma, Role::From);
    }
    if let Some(w) = s.where_clause() {
        p.kw("WHERE");
        p.node(w, Role::Expr(Ex::TOP));
    }
    if !s.group_clause().is_empty() {
        p.kw("GROUP BY");
        if s.group_distinct() {
            p.kw("DISTINCT");
        }
        p.list(s.group_clause(), Sep::Comma, Role::Group);
    } else if s.group_distinct() {
        return Err(invalid(Some(tag), "GROUP BY DISTINCT without a list"));
    }
    if let Some(h) = s.having_clause() {
        p.kw("HAVING");
        p.node(h, Role::Expr(Ex::TOP));
    }
    if !s.window_clause().is_empty() {
        p.kw("WINDOW");
        p.list(s.window_clause(), Sep::Comma, Role::WindowClause);
    }
    Ok(())
}

/// `values_clause` (gram.y L13572-L13587).
fn values<'a>(p: &mut Printer<'a>, s: View<'a, SelectStmt>) -> R {
    if !s.distinct_clause().is_empty()
        || s.into_clause().is_some()
        || !s.target_list().is_empty()
        || !s.from_clause().is_empty()
        || s.where_clause().is_some()
        || !s.group_clause().is_empty()
        || s.group_distinct()
        || s.having_clause().is_some()
        || !s.window_clause().is_empty()
    {
        return Err(invalid(
            Some(NodeTag::SelectStmt),
            "VALUES with clauses of a SELECT",
        ));
    }
    p.kw("VALUES");
    p.list(s.values_lists(), Sep::Comma, Role::Row);
    Ok(())
}

/// ORDER BY, LIMIT or FETCH, and OFFSET.
fn options<'a>(p: &mut Printer<'a>, s: View<'a, SelectStmt>) -> R {
    let tag = NodeTag::SelectStmt;
    if !s.sort_clause().is_empty() {
        p.kw("ORDER BY");
        p.list(s.sort_clause(), Sep::Comma, Role::Sort);
    }
    match s.limit_option() {
        LimitOption::Count => {
            if let Some(c) = s.limit_count() {
                p.kw("LIMIT");
                p.node(c, Role::Expr(Ex::TOP));
            }
        }
        LimitOption::WithTies => {
            if s.sort_clause().is_empty() {
                return Err(invalid(Some(tag), "WITH TIES without ORDER BY"));
            }
            // `FETCH FIRST select_fetch_first_value ROWS WITH TIES`: a
            // `c_expr` or a signed number (gram.y L13413-L13424).
            let c = s
                .limit_count()
                .ok_or_else(|| invalid(Some(tag), "WITH TIES without a count"))?;
            p.kw("FETCH FIRST");
            p.node(c, Role::Expr(Ex::C));
            p.kw("ROWS WITH TIES");
        }
    }
    if let Some(o) = s.limit_offset() {
        p.kw("OFFSET");
        p.node(o, Role::Expr(Ex::TOP));
    }
    Ok(())
}

/// PL/pgSQL's expression: a SELECT's clauses without the keyword
/// (`PLpgSQL_Expr`, gram.y L17560-L17591), which takes WITH TIES and SKIP
/// LOCKED side by side.
fn plpgsql<'a>(p: &mut Printer<'a>, s: View<'a, SelectStmt>) -> R {
    if s.op() != SetOperation::SetopNone
        || s.with_clause().is_some()
        || !s.values_lists().is_empty()
        || s.larg().is_some()
        || s.rarg().is_some()
        || s.all()
    {
        return Err(invalid(
            Some(NodeTag::SelectStmt),
            "a PL/pgSQL expression with WITH, VALUES or a set operation",
        ));
    }
    simple(p, s, false)?;
    options(p, s)?;
    p.list(s.locking_clause(), Sep::Nothing, Role::Lock);
    Ok(())
}

/// A `PLAssignStmt`: `name indirection := expression` (gram.y
/// L17597-L17616), whose `nnames` the parse mode gives.
pub(crate) fn pl_assign<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, nnames: i32) -> R {
    let tag = NodeTag::PlassignStmt;
    let NodeRef::PlassignStmt(a) = node else {
        return Err(invalid(
            Some(node.tag()),
            "an assignment mode's statement that is not PLAssignStmt",
        ));
    };
    if a.nnames() != nnames {
        return Err(invalid(Some(tag), "nnames that is not the parse mode's"));
    }
    check_indirection(a.indirection(), tag)?;
    // `plassign_target`: a ColId, or a parameter, which gram.y names
    // "$n" and which reads back the same as a quoted name.
    p.req_name(a.name(), tag, Class::ColId)?;
    p.list(a.indirection(), Sep::Nothing, Role::Indirection);
    p.op(":=");
    let val = a
        .val()
        .ok_or_else(|| invalid(Some(tag), "an assignment without a value"))?;
    p.node(NodeRef::SelectStmt(val), Role::Select(Sel::Plpgsql));
    Ok(())
}

/// `into_clause` and `OptTempTableName` (gram.y L13124-L13196): the
/// target of SELECT INTO.
fn into_clause<'a>(p: &mut Printer<'a>, i: View<'a, pg_ast::IntoClause>) -> R {
    let tag = NodeTag::IntoClause;
    if !i.col_names().is_empty()
        || i.access_method().is_some()
        || !i.options().is_empty()
        || i.on_commit() != OnCommitAction::OncommitNoop
        || i.table_space_name().is_some()
        || i.view_query().is_some()
        || i.skip_data()
    {
        return Err(invalid(
            Some(tag),
            "SELECT INTO with options of CREATE TABLE AS",
        ));
    }
    let rel = i
        .rel()
        .ok_or_else(|| invalid(Some(tag), "INTO without a table"))?;
    if !rel.inh() || rel.alias().is_some() {
        return Err(invalid(Some(tag), "INTO a table with ONLY or an alias"));
    }
    p.kw("INTO");
    match rel.relpersistence() {
        PERMANENT => {}
        TEMP => p.kw("TEMPORARY"),
        UNLOGGED => p.kw("UNLOGGED"),
        _ => return Err(invalid(Some(tag), "a persistence gram.y does not set")),
    }
    // TABLE keeps a table named like the words before it apart from them.
    p.kw("TABLE");
    qualified_name(p, rel)
}

/// `qualified_name` (gram.y L17309-L17318): `ColId`, then `attr_name`s.
pub(crate) fn qualified_name<'a>(p: &mut Printer<'a>, rel: View<'a, RangeVar>) -> R {
    let tag = NodeTag::RangeVar;
    match (rel.catalogname(), rel.schemaname()) {
        (Some(c), Some(s)) => {
            p.name(c, Class::ColId)?;
            p.p(Punct::Dot);
            p.name(s, Class::ColLabel)?;
            p.p(Punct::Dot);
            p.req_name(rel.relname(), tag, Class::ColLabel)
        }
        (None, Some(s)) => {
            p.name(s, Class::ColId)?;
            p.p(Punct::Dot);
            p.req_name(rel.relname(), tag, Class::ColLabel)
        }
        (None, None) => p.req_name(rel.relname(), tag, Class::ColId),
        (Some(_), None) => Err(invalid(Some(tag), "a catalog without a schema")),
    }
}

/// A plain table name, as locking clauses and the like take it.
pub(crate) fn plain_rel<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let NodeRef::RangeVar(rel) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a table name that is not a RangeVar",
        ));
    };
    if !rel.inh() || rel.relpersistence() != PERMANENT || rel.alias().is_some() {
        return Err(invalid(
            Some(NodeTag::RangeVar),
            "a table name with ONLY, a persistence or an alias",
        ));
    }
    qualified_name(p, rel)
}

/// `alias_clause` (gram.y L13810-L13833), always with `AS`: `AS` keeps an
/// alias named like a keyword that may follow apart from it (`SET` in
/// UPDATE, gram.y L13976).
pub(crate) fn alias<'a>(p: &mut Printer<'a>, a: View<'a, Alias>) -> R {
    p.kw("AS");
    p.req_name(a.aliasname(), NodeTag::Alias, Class::ColId)?;
    if !a.colnames().is_empty() {
        p.column_names(a.colnames());
    }
    Ok(())
}

/// An item of a target list: `value [AS name]`, or `*` (`target_el`,
/// gram.y L17251-L17288).
pub(crate) fn target<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = NodeTag::ResTarget;
    let NodeRef::ResTarget(t) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a target that is not a ResTarget",
        ));
    };
    if !t.indirection().is_empty() {
        return Err(invalid(Some(tag), "a SELECT target with an indirection"));
    }
    let val = t
        .val()
        .ok_or_else(|| invalid(Some(tag), "a target without a value"))?;
    if is_star(val) {
        if t.name().is_some() {
            return Err(invalid(Some(tag), "* with a name"));
        }
        p.p(Punct::Star);
        return Ok(());
    }
    p.node(val, Role::Expr(Ex::TOP));
    if let Some(name) = t.name() {
        p.kw("AS");
        p.name(name, Class::ColLabel)?;
    }
    Ok(())
}

/// An item of FROM (`table_ref`, gram.y L13611-L13699).
pub(crate) fn from_item<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    match node {
        NodeRef::RangeVar(rel) => {
            if rel.relpersistence() != PERMANENT {
                return Err(invalid(
                    Some(NodeTag::RangeVar),
                    "a table in FROM with a persistence",
                ));
            }
            if !rel.inh() {
                p.kw("ONLY");
            }
            qualified_name(p, rel)?;
            if let Some(a) = rel.alias() {
                alias(p, a)?;
            }
            Ok(())
        }
        NodeRef::RangeSubselect(r) => {
            if r.lateral() {
                p.kw("LATERAL");
            }
            let q = r.subquery().ok_or_else(|| {
                invalid(Some(NodeTag::RangeSubselect), "a subquery without a query")
            })?;
            p.node(q, Role::Select(Sel::Parens));
            if let Some(a) = r.alias() {
                alias(p, a)?;
            }
            Ok(())
        }
        NodeRef::RangeFunction(f) => range_function(p, f),
        NodeRef::RangeTableSample(t) => {
            let tag = NodeTag::RangeTableSample;
            let Some(NodeRef::RangeVar(_)) = t.relation() else {
                return Err(invalid(
                    Some(tag),
                    "TABLESAMPLE of something other than a table",
                ));
            };
            p.req(t.relation(), tag, Role::From)?;
            p.kw("TABLESAMPLE");
            func_name(p, t.method(), tag)?;
            if t.args().is_empty() {
                return Err(invalid(Some(tag), "TABLESAMPLE without arguments"));
            }
            p.p(Punct::Call);
            p.list(t.args(), Sep::Comma, Role::Expr(Ex::TOP));
            p.p(Punct::Close);
            if let Some(r) = t.repeatable() {
                p.kw("REPEATABLE");
                p.p(Punct::Open);
                p.node(r, Role::Expr(Ex::TOP));
                p.p(Punct::Close);
            }
            Ok(())
        }
        NodeRef::JoinExpr(j) => match j.alias() {
            // `'(' joined_table ')' alias_clause`.
            Some(a) => {
                p.p(Punct::Open);
                join(p, j)?;
                p.p(Punct::Close);
                alias(p, a)
            }
            None => join(p, j),
        },
        NodeRef::RangeTableFunc(t) => crate::xmltable::range_table_func(p, t),
        NodeRef::JsonTable(t) => crate::json::json_table(p, t),
        _ => Err(invalid(
            Some(node.tag()),
            "an item of FROM that gram.y does not build",
        )),
    }
}

/// `joined_table` (gram.y L13719-L13808), without its alias. JOIN is
/// `%left` (gram.y L903), so a join on the left needs no parentheses, and
/// one on the right always gets them.
fn join<'a>(p: &mut Printer<'a>, j: View<'a, JoinExpr>) -> R {
    let tag = NodeTag::JoinExpr;
    if j.rtindex() != 0 {
        return Err(never_set(tag));
    }
    let larg = j
        .larg()
        .ok_or_else(|| invalid(Some(tag), "a join without a left side"))?;
    let rarg = j
        .rarg()
        .ok_or_else(|| invalid(Some(tag), "a join without a right side"))?;
    let using = !j.using_clause().is_empty();
    if j.join_using_alias().is_some() && !using {
        return Err(invalid(Some(tag), "a USING alias without USING"));
    }
    if using && j.quals().is_some() {
        return Err(invalid(Some(tag), "a join with both USING and ON"));
    }
    let kind = match j.jointype() {
        JoinType::JoinInner => None,
        JoinType::JoinLeft => Some("LEFT"),
        JoinType::JoinFull => Some("FULL"),
        JoinType::JoinRight => Some("RIGHT"),
        _ => return Err(invalid(Some(tag), "a join type gram.y does not build")),
    };
    p.node(larg, Role::From);
    if j.is_natural() {
        if using || j.quals().is_some() {
            return Err(invalid(Some(tag), "NATURAL with USING or ON"));
        }
        p.kw("NATURAL");
        if let Some(k) = kind {
            p.kw(k);
        }
        p.kw("JOIN");
    } else if kind.is_none() && !using && j.quals().is_none() {
        p.kw("CROSS JOIN");
    } else if !using && j.quals().is_none() {
        return Err(invalid(Some(tag), "an outer join without USING or ON"));
    } else {
        if let Some(k) = kind {
            p.kw(k);
        }
        p.kw("JOIN");
    }
    match rarg {
        NodeRef::JoinExpr(r) if r.alias().is_none() => {
            p.p(Punct::Open);
            p.node(rarg, Role::From);
            p.p(Punct::Close);
        }
        _ => p.node(rarg, Role::From),
    }
    if using {
        p.kw("USING");
        p.name_list(j.using_clause(), Class::ColId);
        if let Some(a) = j.join_using_alias() {
            // `opt_alias_clause_for_join_using`: `AS ColId`, no columns.
            if !a.colnames().is_empty() {
                return Err(invalid(Some(tag), "a USING alias with columns"));
            }
            alias(p, a)?;
        }
    } else if let Some(q) = j.quals() {
        p.kw("ON");
        p.node(q, Role::Expr(Ex::TOP));
    }
    Ok(())
}

/// A function in FROM (`func_table` and `func_alias_clause`, gram.y
/// L14032-L14071, L13859-L13886).
fn range_function<'a>(p: &mut Printer<'a>, f: View<'a, pg_ast::RangeFunction>) -> R {
    let tag = NodeTag::RangeFunction;
    if f.lateral() {
        p.kw("LATERAL");
    }
    let functions = f.functions();
    // Each item is the list (function, column definitions or NIL).
    let item =
        |n: Option<NodeRef<'a>>| -> Result<(NodeRef<'a>, Option<ListRef<'a>>), DeparseError> {
            let Some(NodeRef::List(pair)) = n else {
                return Err(invalid(Some(tag), "a function item that is not a list"));
            };
            let items = pair.items();
            match (items.len(), items.get(0), items.get(1)) {
                (2, Some(Some(func)), Some(None)) => Ok((func, None)),
                (2, Some(Some(func)), Some(Some(NodeRef::List(defs))))
                    if !defs.items().is_empty() =>
                {
                    Ok((func, Some(defs.items())))
                }
                _ => Err(invalid(
                    Some(tag),
                    "a function item that is not (function, column definitions)",
                )),
            }
        };
    if f.is_rowsfrom() {
        if functions.is_empty() {
            return Err(invalid(Some(tag), "ROWS FROM without functions"));
        }
        p.kw("ROWS FROM");
        p.p(Punct::Open);
        for (i, n) in functions.iter().enumerate() {
            if i > 0 {
                p.p(Punct::Comma);
            }
            let (func, defs) = item(n)?;
            p.node(func, Role::Expr(Ex::FUNC));
            if let Some(defs) = defs {
                p.kw("AS");
                p.paren_list(defs, Role::ColDef);
            }
        }
        p.p(Punct::Close);
    } else {
        let (1, Some(n)) = (functions.len(), functions.get(0)) else {
            return Err(invalid(
                Some(tag),
                "a function in FROM that is not one function",
            ));
        };
        let (func, defs) = item(n)?;
        if defs.is_some() {
            return Err(invalid(
                Some(tag),
                "column definitions inside a lone function",
            ));
        }
        p.node(func, Role::Expr(Ex::FUNC));
    }
    if f.ordinality() {
        p.kw("WITH ORDINALITY");
    }
    let coldefs = f.coldeflist();
    match f.alias() {
        Some(a) if !coldefs.is_empty() => {
            if !a.colnames().is_empty() {
                return Err(invalid(
                    Some(tag),
                    "an alias with both columns and column definitions",
                ));
            }
            p.kw("AS");
            p.req_name(a.aliasname(), NodeTag::Alias, Class::ColId)?;
            p.paren_list(coldefs, Role::ColDef);
        }
        Some(a) => alias(p, a)?,
        None if !coldefs.is_empty() => {
            p.kw("AS");
            p.paren_list(coldefs, Role::ColDef);
        }
        None => {}
    }
    Ok(())
}

/// A column definition of a function in FROM, or of a composite type:
/// `name type [COLLATE x]` (`TableFuncElement`, gram.y L14111-L14130),
/// whose type is a `Typename`, without `%TYPE`.
pub(crate) fn col_def<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = NodeTag::ColumnDef;
    let NodeRef::ColumnDef(c) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a column definition that is not a ColumnDef",
        ));
    };
    if c.compression().is_some()
        || c.inhcount() != 0
        || !c.is_local()
        || c.is_not_null()
        || c.is_from_type()
        || c.storage() != 0
        || c.storage_name().is_some()
        || c.raw_default().is_some()
        || c.cooked_default().is_some()
        || c.identity() != 0
        || c.identity_sequence().is_some()
        || c.generated() != 0
        || c.coll_oid() != 0
        || !c.constraints().is_empty()
        || !c.fdwoptions().is_empty()
    {
        return Err(invalid(
            Some(tag),
            "a column definition with more than a name, a type and a collation",
        ));
    }
    p.req_name(c.colname(), tag, Class::ColId)?;
    let ty = c
        .type_name()
        .ok_or_else(|| invalid(Some(tag), "a column without a type"))?;
    parts::typename(p, ty)?;
    if let Some(coll) = c.coll_clause() {
        if coll.arg().is_some() {
            return Err(invalid(Some(tag), "a column's COLLATE with an argument"));
        }
        p.kw("COLLATE");
        p.dotted(coll.collname(), Class::ColId, NodeTag::CollateClause)?;
    }
    Ok(())
}

/// A `SortBy` (`sortby`, gram.y L13240-L13258).
pub(crate) fn sort_by<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = NodeTag::SortBy;
    let NodeRef::SortBy(s) = node else {
        return Err(invalid(Some(node.tag()), "a sort key that is not a SortBy"));
    };
    p.req(s.node(), tag, Role::Expr(Ex::TOP))?;
    match s.sortby_dir() {
        SortByDir::SortbyDefault | SortByDir::SortbyAsc | SortByDir::SortbyDesc
            if !s.use_op().is_empty() =>
        {
            return Err(invalid(Some(tag), "an operator without USING"));
        }
        SortByDir::SortbyDefault => {}
        SortByDir::SortbyAsc => p.kw("ASC"),
        SortByDir::SortbyDesc => p.kw("DESC"),
        SortByDir::SortbyUsing => {
            p.kw("USING");
            any_op(p, s.use_op(), tag)?;
        }
    }
    match s.sortby_nulls() {
        SortByNulls::SortbyNullsDefault => {}
        SortByNulls::SortbyNullsFirst => p.kw("NULLS FIRST"),
        SortByNulls::SortbyNullsLast => p.kw("NULLS LAST"),
    }
    Ok(())
}

/// An item of GROUP BY (`group_by_item` and the grouping sets, gram.y
/// L13480-L13520).
pub(crate) fn group_item<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let NodeRef::GroupingSet(g) = node else {
        return expr::expr(p, node, Ex::TOP);
    };
    let tag = NodeTag::GroupingSet;
    let content = g.content();
    match g.kind() {
        GroupingSetKind::GroupingSetEmpty => {
            if !content.is_empty() {
                return Err(invalid(Some(tag), "an empty grouping set with content"));
            }
            p.p(Punct::Open);
            p.p(Punct::Close);
            return Ok(());
        }
        GroupingSetKind::GroupingSetCube => p.kw("CUBE"),
        GroupingSetKind::GroupingSetRollup => p.kw("ROLLUP"),
        GroupingSetKind::GroupingSetSets => p.kw("GROUPING SETS"),
        GroupingSetKind::GroupingSetSimple => {
            return Err(invalid(
                Some(tag),
                "a simple grouping set, which only analysis builds",
            ));
        }
    }
    if content.is_empty() {
        return Err(invalid(Some(tag), "a grouping set without content"));
    }
    let role = if g.kind() == GroupingSetKind::GroupingSetSets {
        Role::Group
    } else {
        Role::Expr(Ex::TOP)
    };
    p.paren_list(content, role);
    Ok(())
}

/// A window of the WINDOW clause: `name AS (specification)`
/// (`window_definition`, gram.y L16387-L16395).
pub(crate) fn window_clause<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = NodeTag::WindowDef;
    let NodeRef::WindowDef(w) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a window that is not a WindowDef",
        ));
    };
    p.req_name(w.name(), tag, Class::ColId)?;
    p.kw("AS");
    window_spec(p, w)
}

/// A common table expression (`common_table_expr`, gram.y
/// L13040-L13117).
pub(crate) fn cte<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let NodeRef::CommonTableExpr(c) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a WITH query that is not a CommonTableExpr",
        ));
    };
    cte_view(p, c)
}

fn cte_view<'a>(p: &mut Printer<'a>, c: View<'a, CommonTableExpr>) -> R {
    if c.cterecursive()
        || c.cterefcount() != 0
        || !c.ctecolnames().is_empty()
        || !c.ctecoltypes().is_empty()
        || !c.ctecoltypmods().is_empty()
        || !c.ctecolcollations().is_empty()
    {
        return Err(never_set(NodeTag::CommonTableExpr));
    }
    p.req_name(c.ctename(), NodeTag::CommonTableExpr, Class::ColId)?;
    if !c.aliascolnames().is_empty() {
        p.column_names(c.aliascolnames());
    }
    p.kw("AS");
    match c.ctematerialized() {
        CteMaterialize::Default => {}
        CteMaterialize::Always => p.kw("MATERIALIZED"),
        CteMaterialize::Never => p.kw("NOT MATERIALIZED"),
    }
    let q = c.ctequery().ok_or_else(|| {
        invalid(
            Some(NodeTag::CommonTableExpr),
            "a WITH query without a query",
        )
    })?;
    match q {
        NodeRef::SelectStmt(_) => p.node(q, Role::Select(Sel::Parens)),
        // `'(' PreparableStmt ')'`.
        NodeRef::InsertStmt(_)
        | NodeRef::UpdateStmt(_)
        | NodeRef::DeleteStmt(_)
        | NodeRef::MergeStmt(_) => {
            p.p(Punct::Open);
            p.node(q, Role::Stmt);
            p.p(Punct::Close);
        }
        _ => {
            return Err(invalid(
                Some(q.tag()),
                "a WITH query that is no SELECT, INSERT, UPDATE, DELETE or MERGE",
            ));
        }
    }
    if let Some(s) = c.search_clause() {
        let tag = NodeTag::CtesearchClause;
        p.kw(if s.search_breadth_first() {
            "SEARCH BREADTH FIRST BY"
        } else {
            "SEARCH DEPTH FIRST BY"
        });
        if s.search_col_list().is_empty() {
            return Err(invalid(Some(tag), "SEARCH without columns"));
        }
        p.list(s.search_col_list(), Sep::Comma, Role::Name(Class::ColId));
        p.kw("SET");
        p.req_name(s.search_seq_column(), tag, Class::ColId)?;
    }
    if let Some(y) = c.cycle_clause() {
        let tag = NodeTag::CtecycleClause;
        if y.cycle_mark_type() != 0
            || y.cycle_mark_typmod() != 0
            || y.cycle_mark_collation() != 0
            || y.cycle_mark_neop() != 0
        {
            return Err(never_set(tag));
        }
        if y.cycle_col_list().is_empty() {
            return Err(invalid(Some(tag), "CYCLE without columns"));
        }
        p.kw("CYCLE");
        p.list(y.cycle_col_list(), Sep::Comma, Role::Name(Class::ColId));
        p.kw("SET");
        p.req_name(y.cycle_mark_column(), tag, Class::ColId)?;
        // The short form's TRUE and FALSE are constants as the long
        // form's are (`opt_cycle_clause`, gram.y L13088-L13117).
        p.kw("TO");
        let value = y
            .cycle_mark_value()
            .ok_or_else(|| invalid(Some(tag), "CYCLE without a mark value"))?;
        p.node(value, Role::Const);
        p.kw("DEFAULT");
        let default = y
            .cycle_mark_default()
            .ok_or_else(|| invalid(Some(tag), "CYCLE without a mark default"))?;
        p.node(default, Role::Const);
        p.kw("USING");
        p.req_name(y.cycle_path_column(), tag, Class::ColId)?;
    }
    Ok(())
}

/// A locking clause (`for_locking_item`, gram.y L13542-L13564).
pub(crate) fn locking<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = NodeTag::LockingClause;
    let NodeRef::LockingClause(l) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a locking clause that is not a LockingClause",
        ));
    };
    p.kw(match l.strength() {
        LockClauseStrength::LcsForupdate => "FOR UPDATE",
        LockClauseStrength::LcsFornokeyupdate => "FOR NO KEY UPDATE",
        LockClauseStrength::LcsForshare => "FOR SHARE",
        LockClauseStrength::LcsForkeyshare => "FOR KEY SHARE",
        LockClauseStrength::LcsNone => {
            return Err(invalid(Some(tag), "a locking clause without a strength"));
        }
    });
    if !l.locked_rels().is_empty() {
        p.kw("OF");
        p.list(l.locked_rels(), Sep::Comma, Role::Rel);
    }
    match l.wait_policy() {
        LockWaitPolicy::LockWaitBlock => {}
        LockWaitPolicy::LockWaitSkip => p.kw("SKIP LOCKED"),
        LockWaitPolicy::LockWaitError => p.kw("NOWAIT"),
    }
    Ok(())
}

/// A row of VALUES: a `List` of expressions.
pub(crate) fn values_row<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let NodeRef::List(row) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a row of VALUES that is not a List",
        ));
    };
    if row.items().is_empty() {
        return Err(invalid(Some(NodeTag::List), "an empty row of VALUES"));
    }
    p.paren_list(row.items(), Role::Expr(Ex::TOP));
    Ok(())
}

/// A table name in a list of them (FOR UPDATE OF).
pub(crate) fn rel<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    plain_rel(p, node)
}

/// A constant (`AexprConst`).
pub(crate) fn constant<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    aexpr_const(p, node)
}
