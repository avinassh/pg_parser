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
//! (gram.y L825-L826).

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::{
    Alias, CommonTableExpr, CteMaterialize, GroupingSetKind, JoinExpr, JoinType, LimitOption,
    LockClauseStrength, LockWaitPolicy, NodeTag, OnCommitAction, RangeVar, SelectStmt,
    SetOperation, SortByDir, SortByNulls,
};

use crate::DeparseError;
use crate::expr::{self, aexpr_const, any_op, func_name, window_spec};
use crate::machine::{Printer, R, Role, Sel, Sep, invalid};
use crate::out::{Class, Punct};
use crate::prec::Ex;

/// `RELPERSISTENCE_PERMANENT`, `_UNLOGGED` and `_TEMP` (pg_class.h
/// L178-L180).
const PERMANENT: u8 = b'p';
const UNLOGGED: u8 = b'u';
const TEMP: u8 = b't';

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
        p.kw(if w.recursive() {
            "WITH RECURSIVE"
        } else {
            "WITH"
        });
        if w.ctes().is_empty() {
            return Err(invalid(Some(NodeTag::WithClause), "WITH without queries"));
        }
        p.list(w.ctes(), Sep::Comma, Role::Cte);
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
    options(p, s)
}

/// `simple_select`'s clauses after `SELECT` (gram.y L12935-L13001), and
/// `PLpgSQL_Expr`'s (gram.y L17560-L17591), which has no INTO.
fn simple<'a>(p: &mut Printer<'a>, s: View<'a, SelectStmt>, into: bool) -> R {
    let tag = NodeTag::SelectStmt;
    let distinct = s.distinct_clause();
    if !distinct.is_empty() {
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
        if !into {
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

/// ORDER BY, LIMIT or FETCH, OFFSET, and FOR UPDATE.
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
    p.list(s.locking_clause(), Sep::Nothing, Role::Lock);
    Ok(())
}

/// PL/pgSQL's expression: a SELECT's clauses without the keyword
/// (`PLpgSQL_Expr`, gram.y L17560-L17591).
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
    options(p, s)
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
fn plain_rel<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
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
fn alias<'a>(p: &mut Printer<'a>, a: View<'a, Alias>) -> R {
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
    let star = match val {
        NodeRef::ColumnRef(c) => {
            c.fields().len() == 1 && matches!(c.fields().first(), Some(Some(NodeRef::AStar(_))))
        }
        _ => false,
    };
    if star {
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
