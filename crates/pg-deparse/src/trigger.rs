//! Triggers: CREATE [CONSTRAINT] TRIGGER, and CREATE and ALTER EVENT
//! TRIGGER.

use pg_ast::view::{NodeRef, View};
use pg_ast::{AlterEventTrigStmt, CreateEventTrigStmt, CreateTrigStmt, NodeTag};
use pg_parser::actions::support::{
    TRIGGER_DISABLED, TRIGGER_FIRES_ALWAYS, TRIGGER_FIRES_ON_ORIGIN, TRIGGER_FIRES_ON_REPLICA,
    TRIGGER_TYPE_AFTER, TRIGGER_TYPE_BEFORE, TRIGGER_TYPE_DELETE, TRIGGER_TYPE_INSERT,
    TRIGGER_TYPE_INSTEAD, TRIGGER_TYPE_TRUNCATE, TRIGGER_TYPE_UPDATE,
};

use crate::expr;
use crate::machine::{Printer, R, Role, Sep, invalid};
use crate::out::{Class, Punct};
use crate::parts::plain_def_elem;
use crate::prec::Ex;
use crate::select;
use crate::table::deferrable;

/// The events of `TriggerOneEvent` (gram.y L6100-L6111), in the order
/// in which they print. `TriggerEvents` (L6076-L6098) ORs their bits and
/// refuses an event named twice, so the tree's columns are those of the
/// one UPDATE.
const EVENTS: [(i32, &str); 4] = [
    (TRIGGER_TYPE_INSERT, "INSERT"),
    (TRIGGER_TYPE_DELETE, "DELETE"),
    (TRIGGER_TYPE_UPDATE, "UPDATE"),
    (TRIGGER_TYPE_TRUNCATE, "TRUNCATE"),
];

/// `CreateTrigStmt` (gram.y L6014-L6068), in either of its forms:
///
/// ```text
/// CREATE [OR REPLACE] TRIGGER name {BEFORE | AFTER | INSTEAD OF} events
///   ON qualified_name [REFERENCING transitions] [FOR EACH ROW]
///   [WHEN (a_expr)] EXECUTE FUNCTION func_name(args)
///
/// CREATE CONSTRAINT TRIGGER name AFTER events ON qualified_name
///   [FROM qualified_name] [DEFERRABLE [INITIALLY DEFERRED]] FOR EACH ROW
///   [WHEN (a_expr)] EXECUTE FUNCTION func_name(args)
/// ```
///
/// A constraint trigger is always AFTER and FOR EACH ROW, has no
/// transition relations and is never OR REPLACE, which its action
/// refuses; only a constraint trigger has a FROM table and the flags of
/// `ConstraintAttributeSpec` (`processCASbits`, L19446-L19547). FOR EACH
/// STATEMENT is the default and prints as nothing (`TriggerForSpec`,
/// L6157-L6170), and PROCEDURE is FUNCTION (`FUNCTION_or_PROCEDURE`,
/// L6187-L6190).
///
/// Every argument is a `String`, whether written as a number, a string
/// or a name (`TriggerFuncArg`, L6198-L6206), so each prints as a string:
/// `f(1, x)` is `f('1', 'x')`.
pub(crate) fn create_trig_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreateTrigStmt>) -> R {
    let tag = NodeTag::CreateTrigStmt;
    // `TriggerActionTime` (L6070-L6074).
    let time = i32::from(s.timing());
    let timing = match time {
        TRIGGER_TYPE_BEFORE => "BEFORE",
        TRIGGER_TYPE_AFTER => "AFTER",
        TRIGGER_TYPE_INSTEAD => "INSTEAD OF",
        _ => {
            return Err(invalid(
                Some(tag),
                "a trigger's timing that is no BEFORE, AFTER or INSTEAD OF",
            ));
        }
    };
    let events = i32::from(s.events());
    let all = EVENTS.iter().fold(0, |all, (bit, _)| all | bit);
    if events == 0 || events & !all != 0 {
        return Err(invalid(
            Some(tag),
            "a trigger's events that are no INSERT, DELETE, UPDATE or TRUNCATE",
        ));
    }
    let columns = s.columns();
    if !columns.is_empty() && events & TRIGGER_TYPE_UPDATE == 0 {
        return Err(invalid(Some(tag), "a trigger's columns without UPDATE"));
    }
    if s.isconstraint() {
        if s.replace() || time != TRIGGER_TYPE_AFTER || !s.row() || !s.transition_rels().is_empty()
        {
            return Err(invalid(
                Some(tag),
                "a constraint trigger that is OR REPLACE, not AFTER or not FOR EACH ROW, \
                 or that has transition relations",
            ));
        }
    } else if s.deferrable() || s.initdeferred() || s.constrrel().is_some() {
        return Err(invalid(
            Some(tag),
            "a trigger that is DEFERRABLE or has a FROM table but is no constraint trigger",
        ));
    }
    let rel = s
        .relation()
        .ok_or_else(|| invalid(Some(tag), "a trigger without a table"))?;
    p.kw("CREATE");
    if s.replace() {
        p.kw("OR REPLACE");
    }
    if s.isconstraint() {
        p.kw("CONSTRAINT");
    }
    p.kw("TRIGGER");
    p.req_name(s.trigname(), tag, Class::ColId)?;
    p.kw(timing);
    let mut first = true;
    for (bit, word) in EVENTS {
        if events & bit == 0 {
            continue;
        }
        if !first {
            p.kw("OR");
        }
        first = false;
        p.kw(word);
        if bit == TRIGGER_TYPE_UPDATE && !columns.is_empty() {
            p.kw("OF");
            p.list(columns, Sep::Comma, Role::Name(Class::ColId));
        }
    }
    p.kw("ON");
    select::plain_rel(p, NodeRef::RangeVar(rel))?;
    if s.isconstraint() {
        // `OptConstrFromTable` (L6208-L6211).
        if let Some(from) = s.constrrel() {
            p.kw("FROM");
            select::plain_rel(p, NodeRef::RangeVar(from))?;
        }
        deferrable(p, tag, s.deferrable(), s.initdeferred())?;
        p.kw("FOR EACH ROW");
    } else {
        transitions(p, s)?;
        if s.row() {
            p.kw("FOR EACH ROW");
        }
    }
    // `TriggerWhen` (L6182-L6185).
    if let Some(w) = s.when_clause() {
        p.kw("WHEN");
        p.p(Punct::Open);
        p.node(w, Role::Expr(Ex::TOP));
        p.p(Punct::Close);
    }
    p.kw("EXECUTE FUNCTION");
    expr::func_name(p, s.funcname(), tag)?;
    p.p(Punct::Call);
    for (i, a) in s.args().iter().enumerate() {
        if i > 0 {
            p.p(Punct::Comma);
        }
        let Some(NodeRef::String(a)) = a else {
            return Err(invalid(
                Some(tag),
                "a trigger's argument that is not a String",
            ));
        };
        p.string(a.sval());
    }
    p.p(Punct::Close);
    Ok(())
}

/// `REFERENCING {OLD | NEW} {TABLE | ROW} AS name ...`
/// (`TriggerReferencing`, gram.y L6113-L6116; `TriggerTransition`,
/// L6123-L6133, where AS is optional).
fn transitions<'a>(p: &mut Printer<'a>, s: View<'a, CreateTrigStmt>) -> R {
    let rels = s.transition_rels();
    if rels.is_empty() {
        return Ok(());
    }
    p.kw("REFERENCING");
    for t in rels.iter() {
        let Some(NodeRef::TriggerTransition(t)) = t else {
            return Err(invalid(
                Some(NodeTag::CreateTrigStmt),
                "a transition relation that is not a TriggerTransition",
            ));
        };
        p.kw(if t.is_new() { "NEW" } else { "OLD" });
        p.kw(if t.is_table() { "TABLE" } else { "ROW" });
        p.kw("AS");
        p.req_name(t.name(), NodeTag::TriggerTransition, Class::ColId)?;
    }
    Ok(())
}

/// `CREATE EVENT TRIGGER name ON event [WHEN tag IN ('a', ...) AND ...]
/// EXECUTE FUNCTION func_name()` (`CreateEventTrigStmt`, gram.y
/// L6263-L6287). Each item of WHEN is a `DefElem` whose argument is a
/// `List` of the strings (`event_trigger_when_item`, L6296-L6299;
/// `event_trigger_value_list`, L6301-L6306).
pub(crate) fn create_event_trig_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, CreateEventTrigStmt>,
) -> R {
    let tag = NodeTag::CreateEventTrigStmt;
    p.kw("CREATE EVENT TRIGGER");
    p.req_name(s.trigname(), tag, Class::ColId)?;
    p.kw("ON");
    p.req_name(s.eventname(), tag, Class::ColLabel)?;
    for (i, item) in s.whenclause().iter().enumerate() {
        p.kw(if i == 0 { "WHEN" } else { "AND" });
        let item = item.ok_or_else(|| invalid(Some(tag), "a WHEN item that is NULL"))?;
        let d = plain_def_elem(item, "a WHEN item that is not a DefElem")?;
        let values = match d.arg() {
            Some(NodeRef::List(l)) if !l.items().is_empty() => l.items(),
            _ => {
                return Err(invalid(
                    Some(NodeTag::DefElem),
                    "a WHEN item without a list of strings",
                ));
            }
        };
        p.req_name(d.defname(), NodeTag::DefElem, Class::ColId)?;
        p.kw("IN");
        p.p(Punct::Open);
        for (j, v) in values.iter().enumerate() {
            if j > 0 {
                p.p(Punct::Comma);
            }
            let Some(NodeRef::String(v)) = v else {
                return Err(invalid(
                    Some(NodeTag::DefElem),
                    "a WHEN item's value that is not a String",
                ));
            };
            p.string(v.sval());
        }
        p.p(Punct::Close);
    }
    p.kw("EXECUTE FUNCTION");
    expr::func_name(p, s.funcname(), tag)?;
    p.p(Punct::Call);
    p.p(Punct::Close);
    Ok(())
}

/// `ALTER EVENT TRIGGER name {ENABLE [REPLICA | ALWAYS] | DISABLE}`
/// (`AlterEventTrigStmt`, gram.y L6308-L6317; `enable_trigger`,
/// L6319-L6324).
pub(crate) fn alter_event_trig_stmt<'a>(p: &mut Printer<'a>, s: View<'a, AlterEventTrigStmt>) -> R {
    let tag = NodeTag::AlterEventTrigStmt;
    let state = match s.tgenabled() {
        TRIGGER_FIRES_ON_ORIGIN => "ENABLE",
        TRIGGER_FIRES_ON_REPLICA => "ENABLE REPLICA",
        TRIGGER_FIRES_ALWAYS => "ENABLE ALWAYS",
        TRIGGER_DISABLED => "DISABLE",
        _ => {
            return Err(invalid(
                Some(tag),
                "an event trigger's state that is no ENABLE, ENABLE REPLICA, ENABLE ALWAYS or DISABLE",
            ));
        }
    };
    p.kw("ALTER EVENT TRIGGER");
    p.req_name(s.trigname(), tag, Class::ColId)?;
    p.kw(state);
    Ok(())
}
