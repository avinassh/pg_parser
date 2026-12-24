//! Relations other than tables, and the rules that rewrite queries on
//! relations: CREATE and ALTER SEQUENCE, CREATE VIEW and CREATE RULE.

use pg_ast::view::{NodeRef, View};
use pg_ast::{AlterSeqStmt, CmdType, CreateSeqStmt, NodeTag, RuleStmt, ViewCheckOption, ViewStmt};

use crate::machine::{Printer, R, Role, Sel, Sep, invalid};
use crate::out::{Class, Punct};
use crate::parts::if_exists;
use crate::prec::Ex;
use crate::select::{self, TEMP, UNLOGGED};
use crate::table::{created, with_reloptions};

/// `CREATE OptTemp SEQUENCE [IF NOT EXISTS] qualified_name
/// [SeqOptList]` (`CreateSeqStmt`, gram.y L4946-L4969; `OptSeqOptList`,
/// L4993-L4995). The owner and `for_identity` are left unset: analysis
/// sets them, for the sequence of a serial or identity column.
pub(crate) fn create_seq_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreateSeqStmt>) -> R {
    let tag = NodeTag::CreateSeqStmt;
    if s.owner_id() != 0 || s.for_identity() {
        return Err(invalid(
            Some(tag),
            "a sequence with an owner or for an identity column, which analysis makes",
        ));
    }
    let rel = s
        .sequence()
        .ok_or_else(|| invalid(Some(tag), "CREATE SEQUENCE without a sequence"))?;
    p.kw("CREATE");
    created(p, rel, &[TEMP, UNLOGGED])?;
    p.kw("SEQUENCE");
    if s.if_not_exists() {
        p.kw("IF NOT EXISTS");
    }
    select::qualified_name(p, rel)?;
    p.list(s.options(), Sep::Nothing, Role::SeqOption);
    Ok(())
}

/// `ALTER SEQUENCE [IF EXISTS] qualified_name SeqOptList`
/// (`AlterSeqStmt`, gram.y L4971-L4991), with one option at least
/// (`SeqOptList`, L5001-L5003). As in CREATE SEQUENCE, only analysis
/// sets `for_identity`.
pub(crate) fn alter_seq_stmt<'a>(p: &mut Printer<'a>, s: View<'a, AlterSeqStmt>) -> R {
    let tag = NodeTag::AlterSeqStmt;
    if s.for_identity() {
        return Err(invalid(
            Some(tag),
            "a sequence for an identity column, which analysis makes",
        ));
    }
    if s.options().is_empty() {
        return Err(invalid(Some(tag), "ALTER SEQUENCE without an option"));
    }
    let rel = s
        .sequence()
        .ok_or_else(|| invalid(Some(tag), "ALTER SEQUENCE without a sequence"))?;
    p.kw("ALTER SEQUENCE");
    if_exists(p, s.missing_ok());
    select::plain_rel(p, NodeRef::RangeVar(rel))?;
    p.list(s.options(), Sep::Nothing, Role::SeqOption);
    Ok(())
}

/// `CREATE [OR REPLACE] OptTemp VIEW qualified_name [(columns)] [WITH
/// (options)] AS SelectStmt [WITH [LOCAL] CHECK OPTION]` (`ViewStmt`,
/// gram.y L11286-L11352; `opt_check_option`, L11354-L11359).
///
/// CREATE RECURSIVE VIEW has no form of its own in the tree: its action
/// builds the query that the view stands for (`makeRecursiveViewSelect`,
/// L19673-L19719),
///
/// ```text
/// CREATE RECURSIVE VIEW v (a, b) AS q
///   = CREATE VIEW v (a, b) AS WITH RECURSIVE v (a, b) AS (q) SELECT a, b FROM v
/// ```
///
/// and that query, printed as it stands, parses to the same tree.
pub(crate) fn view_stmt<'a>(p: &mut Printer<'a>, s: View<'a, ViewStmt>) -> R {
    let tag = NodeTag::ViewStmt;
    let rel = s
        .view()
        .ok_or_else(|| invalid(Some(tag), "CREATE VIEW without a view"))?;
    let query = match s.query() {
        Some(q @ NodeRef::SelectStmt(_)) => q,
        _ => return Err(invalid(Some(tag), "a view whose query is not a SELECT")),
    };
    p.kw("CREATE");
    if s.replace() {
        p.kw("OR REPLACE");
    }
    created(p, rel, &[TEMP, UNLOGGED])?;
    p.kw("VIEW");
    select::qualified_name(p, rel)?;
    if !s.aliases().is_empty() {
        p.column_names(s.aliases());
    }
    with_reloptions(p, s.options());
    p.kw("AS");
    let sel = match s.with_check_option() {
        ViewCheckOption::NoCheckOption => Sel::Plain,
        _ => crate::json::query_before_with(query),
    };
    p.node(query, Role::Select(sel));
    match s.with_check_option() {
        ViewCheckOption::NoCheckOption => {}
        ViewCheckOption::LocalCheckOption => p.kw("WITH LOCAL CHECK OPTION"),
        ViewCheckOption::CascadedCheckOption => p.kw("WITH CHECK OPTION"),
    }
    Ok(())
}

/// `CREATE [OR REPLACE] RULE name AS ON event TO qualified_name [WHERE
/// a_expr] DO [INSTEAD] actions` (`RuleStmt`, gram.y L10972-L10987;
/// `event`, L11024-L11028; `opt_instead`, L11030-L11034, where ALSO is
/// the default).
///
/// The actions (`RuleActionList`, L10989-L10993) are NOTHING when there
/// are none, one action alone, or several in brackets, separated by
/// semicolons. `RuleActionMulti` (L10996-L11009) drops the empty
/// statements between semicolons, so the tree has none, and a list of
/// one in brackets is the list of one alone.
pub(crate) fn rule_stmt<'a>(p: &mut Printer<'a>, s: View<'a, RuleStmt>) -> R {
    let tag = NodeTag::RuleStmt;
    let rel = s
        .relation()
        .ok_or_else(|| invalid(Some(tag), "a rule without a relation"))?;
    let event = match s.event() {
        CmdType::CmdSelect => "SELECT",
        CmdType::CmdUpdate => "UPDATE",
        CmdType::CmdDelete => "DELETE",
        CmdType::CmdInsert => "INSERT",
        _ => {
            return Err(invalid(
                Some(tag),
                "a rule on an event that is no SELECT, UPDATE, DELETE or INSERT",
            ));
        }
    };
    let actions = s.actions();
    for a in actions.iter() {
        match a {
            Some(
                NodeRef::SelectStmt(_)
                | NodeRef::InsertStmt(_)
                | NodeRef::UpdateStmt(_)
                | NodeRef::DeleteStmt(_)
                | NodeRef::NotifyStmt(_),
            ) => {}
            Some(other) => {
                return Err(invalid(
                    Some(other.tag()),
                    "a rule's action that is no SELECT, INSERT, UPDATE, DELETE or NOTIFY",
                ));
            }
            None => return Err(invalid(Some(tag), "a rule's action that is NULL")),
        }
    }
    p.kw("CREATE");
    if s.replace() {
        p.kw("OR REPLACE");
    }
    p.kw("RULE");
    p.req_name(s.rulename(), tag, Class::ColId)?;
    p.kw("AS ON");
    p.kw(event);
    p.kw("TO");
    select::plain_rel(p, NodeRef::RangeVar(rel))?;
    if let Some(w) = s.where_clause() {
        p.kw("WHERE");
        p.node(w, Role::Expr(Ex::TOP));
    }
    p.kw("DO");
    if s.instead() {
        p.kw("INSTEAD");
    }
    match actions.len() {
        0 => p.kw("NOTHING"),
        1 => p.list(actions, Sep::Nothing, Role::Stmt),
        _ => {
            p.p(Punct::Open);
            for (i, a) in actions.iter().flatten().enumerate() {
                if i > 0 {
                    p.p(Punct::Semi);
                }
                p.node(a, Role::Stmt);
            }
            p.p(Punct::Close);
        }
    }
    Ok(())
}
